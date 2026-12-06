def guard(a, i)
  x = a[i]
  return 0 if i >= a.size
  x + 1
end

def get(a, i)
  v = a[i]
  return v
end

def push(a, i)
  out = []
  x = a[i]
  out << x
  out
end

def fmt(a, i)
  x = a[i]
  "%s" % x
end

def cmp(a, i)
  q = a[i]
  q >= 4
end

p guard([1, 2], 5)
p guard([1, 2], 1)
p get([1, 2], 5)
p push([1, 2], 5)
p fmt([1, 2], 5)
p cmp([5, 2], 0)
