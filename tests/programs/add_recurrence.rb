def ar_step(x)
  (x ^ 1) + 1
end

def ar_chain(start, n)
  total = start
  i = 0
  while i < n
    total = ar_step(total + i)
    total = ar_step(total + i)
    i += 1
  end
  total
end

def ar_grow(n, acc)
  if n == 0
    acc
  else
    ar_grow(n - 1, acc + acc + n)
  end
end

def ar_tri(x, y, z)
  if x <= y
    y
  else
    ar_tri(ar_tri(x - 1, y, z), ar_tri(y - 1, z, x), ar_tri(z - 1, x, y))
  end
end

def ar_mix(n, seed)
  a = seed
  b = seed ^ 6148914691236517205
  i = 0
  while i < n
    a = (a ^ b) + i
    b = (b & a) + (a | i)
    i += 1
  end
  a + b
end

puts ar_chain(0, 100)
puts ar_chain(4611686018427387800, 40)
puts ar_chain(-4611686018427387904, 40)
puts ar_grow(10, 1)
puts ar_grow(70, 1)
puts ar_tri(8, 4, 0)
puts ar_tri(4611686018427387903, 4611686018427387899, 4611686018427387896)
puts ar_mix(10, 3)
puts ar_mix(80, 4611686018427387903)
