def assign_default(a = b = 1)
  b
end

def paren_default(a = (b = 1))
  b
end

def block_default(a = b = 1)
  yield
end
