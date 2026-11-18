def tr_tarai(x, y, z)
  if y < x
    tr_tarai(tr_tarai(x - 1, y, z), tr_tarai(y - 1, z, x), tr_tarai(z - 1, x, y))
  else
    y
  end
end

def tr_swap(a, b, n)
  return a - b if n == 0
  tr_swap(b, a, n - 1)
end

def tr_two(a, b)
  if a > b
    tr_two(b, a)
  elsif a == b
    a
  else
    tr_two(a + 1, b)
  end
end

def tr_header(n, acc)
  m = n & 7
  return acc + m if m == 0
  tr_header(n - 1, acc + m)
end

def tr_header_sites(n, acc)
  m = n & 7
  k = m ^ 3
  if k == 3
    acc + k
  elsif k > 4
    tr_header_sites(n - 1, acc + m)
  else
    tr_header_sites(n - 1, acc + k + m)
  end
end

def tr_grow(n, acc)
  return acc if n == 0
  tr_grow(n - 1, acc * 3)
end

def tr_edge(a, b)
  return b if a == 0
  tr_edge(a - 1, a + b)
end

def tr_raise(n, m)
  raise ArgumentError, "deep" if n == 3
  return m if n == 0
  tr_raise(n - 1, m)
end

def tr_rescue(n, m)
  raise ArgumentError, "deep" if n == 3
  return m if n == 0
  tr_rescue(n - 1, m)
rescue ArgumentError
  -m
end

def tr_wide(n, acc)
  m1 = n & 7
  m2 = m1 ^ 2
  m3 = m2 ^ 3
  m4 = m3 ^ 4
  m5 = m4 ^ 5
  m6 = m5 ^ 6
  m7 = m6 ^ 7
  m8 = m7 ^ 8
  m9 = m8 ^ 9
  m10 = m9 ^ 10
  m11 = m10 ^ 11
  m12 = m11 ^ 12
  m13 = m12 ^ 13
  m14 = m13 ^ 14
  m15 = m14 ^ 15
  m16 = m15 ^ 16
  m17 = m16 ^ 17
  m18 = m17 ^ 18
  m19 = m18 ^ 19
  m20 = m19 ^ 20
  m21 = m20 ^ 21
  m22 = m21 ^ 22
  m23 = m22 ^ 23
  m24 = m23 ^ 24
  m25 = m24 ^ 25
  return acc + m25 if m25 == 0
  tr_wide(n - 1, acc + m25)
end

puts tr_tarai(10, 5, 0)
puts tr_swap(10, 3, 0)
puts tr_swap(10, 3, 1)
puts tr_swap(10, 3, 7)
puts tr_two(10, 1)
puts tr_two(1, 11)
puts tr_header(15, 0)
puts tr_header(4611686018427387903, 0)
puts tr_header_sites(22, 0)
puts tr_header_sites(-3, 4611686018427387900)
puts tr_grow(40, 1)
puts tr_grow(100, 1)
puts tr_edge(100, 0)
puts tr_edge(10, 4611686018427387900)
puts tr_raise(2, 7)
puts tr_rescue(2, 7)
puts tr_rescue(5, 7)
begin
  tr_raise(5, 7)
rescue ArgumentError => e
  puts e.message
end
begin
  tr_raise(6, 7)
rescue ArgumentError => e
  puts e.backtrace.size
end
puts tr_wide(20, 0)
