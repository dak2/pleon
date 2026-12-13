use rustc_hash::FxHashMap;

use super::{Function, Inst, Value};

impl Function {
    // Not left to LLVM: a call between two reads may store, so it cannot
    // tell the slot stays set.
    pub(super) fn drop_repeat_unset_checks(&mut self) {
        if (self.blocks.iter().flat_map(|b| &b.insts))
            .filter(|i| matches!(i, Inst::IsUnset { .. }))
            .nth(1)
            .is_none()
        {
            return;
        }
        const NONE: u32 = u32::MAX;
        let nvalues = self.value_reprs.len();
        let mut slot_ids: FxHashMap<(Value, u32), usize> = FxHashMap::default();
        let mut slot_of: Vec<Option<(Value, u32)>> = vec![None; nvalues];
        let mut checks: Vec<u32> = vec![NONE; nvalues];
        let mut ncheck = 0;
        let mut consts: Vec<bool> = vec![false; nvalues];
        for inst in self.blocks.iter().flat_map(|b| &b.insts) {
            match *inst {
                Inst::IvarGet { dst, obj, offset } => {
                    slot_of[dst.0 as usize] = Some((obj, offset));
                }
                Inst::IsUnset { dst, val } => {
                    if let Some(slot) = slot_of[val.0 as usize] {
                        let n = slot_ids.len();
                        checks[dst.0 as usize] = *slot_ids.entry(slot).or_insert(n) as u32;
                        ncheck += 1;
                    }
                }
                Inst::ConstInt { dst, .. } => consts[dst.0 as usize] = true,
                _ => {}
            }
        }
        if ncheck < 2 {
            return;
        }
        let words = slot_ids.len().div_ceil(64);
        // Not a store of a constant: allocation writes a late slot's hole
        // word that way.
        let stored = |inst: &Inst| match *inst {
            Inst::IvarSet { obj, offset, val } if !consts[val.0 as usize] => {
                slot_ids.get(&(obj, offset)).copied()
            }
            _ => None,
        };
        let order = self.reverse_postorder();
        let n = self.blocks.len();
        let mut reached = vec![false; n];
        reached[0] = true;
        // Not empty at first: a loop header is entered again from below,
        // and only the fixpoint learns what holds on that edge.
        let mut known_in = vec![u64::MAX; n * words];
        known_in[..words].fill(0);
        let mut incoming = vec![0u64; n * words];
        let mut has_incoming = vec![false; n];
        let mut known = vec![0u64; words];
        let mut changed = true;
        while changed {
            changed = false;
            has_incoming.fill(false);
            has_incoming[0] = true;
            incoming[..words].fill(0);
            for &b in &order {
                let b = b as usize;
                if !reached[b] {
                    continue;
                }
                known.copy_from_slice(&known_in[b * words..][..words]);
                // Not the previous round's facts alone: the sweep follows
                // reverse postorder, so what a predecessor just learned
                // reaches this block in the same round.
                if has_incoming[b] {
                    for (k, i) in known.iter_mut().zip(&incoming[b * words..][..words]) {
                        *k &= *i;
                    }
                }
                for inst in &self.blocks[b].insts {
                    if let Some(s) = stored(inst) {
                        known[s / 64] |= 1 << (s % 64);
                    }
                    for (t, _) in inst.successors() {
                        let checked = match inst {
                            Inst::Branch { cond, then_, else_ }
                                if then_.0 != else_.0
                                    && t == else_.0
                                    && checks[cond.0 as usize] != NONE =>
                            {
                                Some(checks[cond.0 as usize] as usize)
                            }
                            _ => None,
                        };
                        let t = t.0 as usize;
                        reached[t] = true;
                        let acc = &mut incoming[t * words..][..words];
                        let first = !std::mem::replace(&mut has_incoming[t], true);
                        for (w, (a, k)) in acc.iter_mut().zip(&known).enumerate() {
                            let mut edge = *k;
                            if let Some(s) = checked
                                && s / 64 == w
                            {
                                edge |= 1 << (s % 64);
                            }
                            *a = if first { edge } else { *a & edge };
                        }
                    }
                }
            }
            for b in 0..n {
                if !has_incoming[b] {
                    continue;
                }
                let row = &mut known_in[b * words..][..words];
                for (k, i) in row.iter_mut().zip(&incoming[b * words..][..words]) {
                    let next = *k & *i;
                    changed |= next != *k;
                    *k = next;
                }
            }
        }
        // Not decided at the check: an integer's check may move into the
        // operator's slow path, past a store or a later check of the slot,
        // so what counts is whether the word was loaded from a set slot.
        let mut set_at_load = vec![false; nvalues];
        for b in 0..n {
            if !reached[b] {
                continue;
            }
            known.copy_from_slice(&known_in[b * words..][..words]);
            for inst in &self.blocks[b].insts {
                if let Some(s) = stored(inst) {
                    known[s / 64] |= 1 << (s % 64);
                }
                if let Inst::IvarGet { dst, obj, offset } = *inst
                    && slot_ids
                        .get(&(obj, offset))
                        .is_some_and(|&s| known[s / 64] >> (s % 64) & 1 != 0)
                {
                    set_at_load[dst.0 as usize] = true;
                }
            }
        }
        for inst in self.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Inst::IsUnset { dst, val } = *inst
                && set_at_load[val.0 as usize]
            {
                *inst = Inst::ConstBool { dst, val: false };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use smallvec::smallvec;

    use super::super::{BlockId, FuncId, Function, Inst, Repr};

    #[test]
    fn a_slot_checked_once_is_not_checked_below() {
        let mut f = Function::new("f");
        let obj = f.new_value(Repr::Ptr);
        let (a, ha, b, hb) = (
            f.new_value(Repr::Tagged),
            f.new_value(Repr::I8),
            f.new_value(Repr::Tagged),
            f.new_value(Repr::I8),
        );
        let (raise, ok, raise2, done) =
            (f.new_block(), f.new_block(), f.new_block(), f.new_block());
        f.blocks[0].params = smallvec![obj];
        let check = |dst, val, then: BlockId, else_: BlockId| {
            [
                Inst::IsUnset { dst, val },
                Inst::Branch {
                    cond: dst,
                    then_: Box::new((then, smallvec![])),
                    else_: Box::new((else_, smallvec![])),
                },
            ]
        };
        f.blocks[0].insts = vec![Inst::IvarGet {
            dst: a,
            obj,
            offset: 16,
        }];
        f.blocks[0].insts.extend(check(ha, a, raise, ok));
        f.blocks[raise.0 as usize].insts = vec![Inst::Unreachable];
        f.blocks[ok.0 as usize].insts = vec![
            Inst::CallStatic {
                dst: None,
                func: FuncId(0),
                args: smallvec![],
            },
            Inst::IvarGet {
                dst: b,
                obj,
                offset: 16,
            },
        ];
        f.blocks[ok.0 as usize]
            .insts
            .extend(check(hb, b, raise2, done));
        f.blocks[raise2.0 as usize].insts = vec![Inst::Unreachable];
        f.blocks[done.0 as usize].insts = vec![Inst::Return { value: None }];
        f.drop_repeat_unset_checks();
        assert!(matches!(f.blocks[0].insts[1], Inst::IsUnset { .. }));
        assert!(matches!(
            f.blocks[ok.0 as usize].insts[2],
            Inst::ConstBool { val: false, .. }
        ));
    }

    #[test]
    fn a_slot_checked_on_every_path_or_stored_is_not_checked_after() {
        let mut f = Function::new("f");
        let (obj, cond, v) = (
            f.new_value(Repr::Ptr),
            f.new_value(Repr::I8),
            f.new_value(Repr::Tagged),
        );
        let [a, b, c, d] = [(); 4].map(|_| f.new_value(Repr::Tagged));
        let [ha, hb, hc, hd] = [(); 4].map(|_| f.new_value(Repr::I8));
        let [left, right, raise, ok_l, ok_r, join, stored] = [(); 7].map(|_| f.new_block());
        f.blocks[0].params = smallvec![obj, cond, v];
        let br = |cond, then: BlockId, else_: BlockId| Inst::Branch {
            cond,
            then_: Box::new((then, smallvec![])),
            else_: Box::new((else_, smallvec![])),
        };
        let jump = |target| Inst::Jump {
            target,
            args: smallvec![],
        };
        let get = |dst| Inst::IvarGet {
            dst,
            obj,
            offset: 16,
        };
        f.blocks[0].insts = vec![br(cond, left, right)];
        for (blk, dst, h, ok) in [(left, a, ha, ok_l), (right, b, hb, ok_r)] {
            f.blocks[blk.0 as usize].insts = vec![
                get(dst),
                Inst::IsUnset { dst: h, val: dst },
                br(h, raise, ok),
            ];
            f.blocks[ok.0 as usize].insts = vec![jump(join)];
        }
        f.blocks[raise.0 as usize].insts = vec![Inst::Unreachable];
        f.blocks[join.0 as usize].insts = vec![
            get(c),
            Inst::IsUnset { dst: hc, val: c },
            br(hc, raise, stored),
        ];
        f.blocks[stored.0 as usize].insts = vec![
            Inst::IvarSet {
                obj,
                offset: 24,
                val: v,
            },
            Inst::IvarGet {
                dst: d,
                obj,
                offset: 24,
            },
            Inst::IsUnset { dst: hd, val: d },
            Inst::Return { value: None },
        ];
        f.drop_repeat_unset_checks();
        let at = |blk: BlockId, i: usize| &f.blocks[blk.0 as usize].insts[i];
        assert!(matches!(at(left, 1), Inst::IsUnset { .. }));
        assert!(matches!(at(join, 1), Inst::ConstBool { val: false, .. }));
        assert!(matches!(at(stored, 2), Inst::ConstBool { val: false, .. }));
    }

    #[test]
    fn a_check_of_a_word_loaded_before_the_slot_was_set_stays() {
        let mut f = Function::new("f");
        let (obj, v) = (f.new_value(Repr::Ptr), f.new_value(Repr::Tagged));
        let [a, b] = [(); 2].map(|_| f.new_value(Repr::Tagged));
        let [ha, hb] = [(); 2].map(|_| f.new_value(Repr::I8));
        let (raise, ok, done) = (f.new_block(), f.new_block(), f.new_block());
        f.blocks[0].params = smallvec![obj, v];
        let get = |dst| Inst::IvarGet {
            dst,
            obj,
            offset: 16,
        };
        let br = |cond, then: BlockId, else_: BlockId| Inst::Branch {
            cond,
            then_: Box::new((then, smallvec![])),
            else_: Box::new((else_, smallvec![])),
        };
        f.blocks[0].insts = vec![
            get(a),
            Inst::IvarSet {
                obj,
                offset: 16,
                val: v,
            },
            get(b),
            Inst::IsUnset { dst: hb, val: b },
            br(hb, raise, ok),
        ];
        f.blocks[raise.0 as usize].insts = vec![Inst::Unreachable];
        f.blocks[ok.0 as usize].insts =
            vec![Inst::IsUnset { dst: ha, val: a }, br(ha, raise, done)];
        f.blocks[done.0 as usize].insts = vec![Inst::Return { value: None }];
        f.drop_repeat_unset_checks();
        assert!(matches!(
            f.blocks[0].insts[3],
            Inst::ConstBool { val: false, .. }
        ));
        assert!(matches!(
            f.blocks[ok.0 as usize].insts[0],
            Inst::IsUnset { .. }
        ));
    }
}
