p "héllo".include?("ll")
p "héllo".include?("x")
p "abc".include?("")
p "a,b".include?(",") || "a".include?("\"")

b = "\0é".b
p b
p b.length
p b[1]
p b[0]
p b.index(169.chr)
p b.include?(169.chr)
p b.include?("é".b)
p b.start_with?("\0")
p b.split("").size
p b == "\0é"
p b == "\0é".b
p "abc".b == "abc"
p "é".b <=> "é"
p "é" <=> "é".b
p "abc".b <=> "abc"
p "\0".b * 3

buf = "\0".b * 4
buf.setbyte(0, 200)
p buf.length
p buf.getbyte(0)
p buf
buf << 233
p buf
p buf.bytesize

s = +""
s << b
p s.length
t = "x" + b
p t.length
p "#{b}!".length
p 200.chr == 200.chr.b
p 200.chr.length
h = { "é" => 1 }
p h["é".b]
p h["é"]

big = "\0".b * 100_000
big.setbyte(99_999, 7)
p big.bytesize
p big.getbyte(50_000)
p big.getbyte(99_999)
big << "z"
p big.bytesize
p big.getbyte(100_000)
p 255.chr * 3
p "-" * 7
