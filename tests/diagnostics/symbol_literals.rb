class SlPad
  def down(n) = n

  private

  def hidden(n) = n
end

def sl_kind(t) = t.to_s

def sl_errors(t, s, pad)
  sl_kind(:dwon)
  sl_kind(s)
  pad.send(s, 1)
  pad.send(:puts, 1)
  pad.public_send(:hidden, 1)
  puts(t == :dwon)
  case t
  when :dwon then 1
  else 2
  end
end

# Names the defs above, so their errors stay errors.
[:sl_errors].size
