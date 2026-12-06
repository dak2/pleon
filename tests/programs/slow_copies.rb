# Callees recurse on a path these inputs never take, so release builds
# keep them as calls instead of inlining them.
def sc_work(n)
  s = 0
  i = 0
  while i < n
    s += (i * i) % 7
    i += 1
  end
  s
end

def sc_fib(n)
  if n < 2
    n
  else
    sc_fib(n - 1) + sc_fib(n - 2)
  end
end

def sc_leaf(x)
  return sc_leaf(x - 100) + 200 if x > 100

  x * 2
end

def sc_mid(x)
  return sc_mid(x - 100) + 200 if x > 100

  sc_leaf(x) + 1
end

acc = 4611686018427387900
k = 0
while k < 5
  acc += sc_work(1000)
  acc += sc_fib(10)
  acc += sc_mid(k)
  k += 1
end
puts acc
