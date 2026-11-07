def fma_fused(a, b, c)
  a * b + c
end

def fma_split(a, b, c)
  t = a * b
  t + c
end

def fma_nested(a, b, c, d)
  c - (a * b) + d * a
end

def fma_local_write(a, b, c)
  a += b * c
  a
end

puts fma_fused(1.5, 2.0, 0.25)
puts fma_split(1.5, 2.0, 0.25)
puts fma_nested(1.5, 2.0, 8.0, 0.5)
puts fma_local_write(0.25, 1.5, 2.0)
