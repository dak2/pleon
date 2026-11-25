class TdcBox
  NAMES = { a: 1 }
  WRONG = [1, 2]
  A, B = [1, 2]
  def names = NAMES
end

# Names the defs above, so their errors stay errors.
[:names].size
