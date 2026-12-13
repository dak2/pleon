def ir_lcg(n)
  seed = 12345
  k = 0
  while k < n
    seed = (seed * 1103515245 + 12345) % 2147483648
    k += 1
  end
  seed
end

def ir_upto(n)
  s = 0
  i = 0
  while i <= 10
    s = s + i * i
    i = i + 1
  end
  s + n
end

def ir_bytes(str)
  h = 0
  i = 0
  while i < str.bytesize
    h = (h * 31 + str.getbyte(i)) & 65535
    i = i + 1
  end
  h
end

def ir_mods(x)
  [x % 7, x % -7, (x & 255) * 2, (x >> 3) - 1, x / 2]
end

def ir_nilable(a)
  q = a[0]
  if q >= 4
    q - 1
  else
    0
  end
end

puts ir_lcg(1000)
puts ir_upto(1)
puts ir_bytes("hello, ranges")
p ir_mods(-100)
p ir_mods(9223372036854775807)
puts ir_nilable([9])
puts ir_nilable([-9223372036854775807])
