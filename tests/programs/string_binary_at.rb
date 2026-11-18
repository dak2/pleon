b = "a\0é".b
x = b[0]
if x
  p x == "a".b
  p x == "a"
  p x.frozen?
  p x.length
end
p b[1] == "\0".b
p b[-1] == 169.chr
p b[-1]
p b[3]
p b[4]
y = b[0]
if y
  y << "z"
  p y
end
p b[0]
c = "abc".b
c.setbyte(1, 200)
p c[0] == "a".b
p c[1] == 200.chr
p c[2]
d = "xyz".b << "w"
p d[3] == "w".b
d << 200
p d[4] == 200.chr
p d[-1]
2.times do
  e = "é".b
  p e.frozen?
  p e.length
  e << "!"
  p e
end
f = "abc".b
f << "d"
p f
p "é".b[1]
p "é".b == "é"
