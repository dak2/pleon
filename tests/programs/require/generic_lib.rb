def gen_wrap(value)
  [value]
end

def gen_pair(value)
  out = gen_wrap(value)
  out << value
  out
end
