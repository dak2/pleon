def aa_pick(m, on, i)
  if on && (s = m[i])
    s.size
  else
    -1
  end
end

def aa_count(m)
  n = 0
  i = 0
  while i < m.size
    if i.even? && (t = m[i])
      n += t.size
    end
    i += 1
  end
  n
end

def aa_outer(m, c, on)
  n = 0
  if c
    if on && (x = m[0])
      n = x.size
    end
  end
  while n < 3
    n += 1
  end
  n
end

def aa_guard(m, on)
  return -1 unless on && (x = m[0])
  x.size
end

m = [[1, 2], nil, [3]]
p aa_pick(m, true, 0), aa_pick(m, true, 1), aa_pick(m, false, 0)
p aa_count(m)
p aa_outer(m, true, true), aa_outer(m, false, true)
p aa_guard(m, true), aa_guard(m, false)

def aa_other(c)
  if c
    s = 1.5
    p s
  end
  3
end

def aa_flag(on, v)
  if on && (x = v)
    x ? 1 : 2
  else
    -1
  end
end

def aa_unless(on, v)
  unless on || (x = v)
    x ? 5 : 6
  else
    7
  end
end

def aa_between(m, on)
  if on && ((t = m.size) > 0) && (u = m[0])
    u.size
  else
    0
  end
end

p aa_other(true), aa_other(false)
p aa_flag(true, true), aa_flag(false, true), aa_flag(true, false)
p aa_unless(true, true), aa_unless(false, true), aa_unless(false, false)
p aa_between(m, true), aa_between(m, false)
