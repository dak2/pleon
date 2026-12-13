def header(buf)
  a = buf[4]
  b = buf[5]
  c = [1, buf[8]].max
  d = buf[1]
  puts d.to_s
  return a, b, c
end

def mask(xs, i)
  byte = xs[i]
  byte & 0x0f
end

p header([1, 2, 3, 4, 5, 6, 7, 8, 9])
p mask([0x3c, 0x12], 1)
