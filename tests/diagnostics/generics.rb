def gen_id(x)
  x
end

def gen_len(x)
  x.size
end

def gen_ret(x)
  1
end

def gen_free
  []
end

gen_id(nil)
gen_free

# Names the defs above, so their errors stay errors.
[:gen_len, :gen_ret].size
