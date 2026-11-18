s = +"a"
s.setbyte(0, 200)
s.setbyte(0, 97)
p s == "a".b
p "a".b == s
p s <=> "a".b
a = "é".b
b = +"é"
p a == b, b == a
b.setbyte(0, 97); b.setbyte(1, 97)
a.setbyte(0, 97); a.setbyte(1, 97)
p a == b, b == a, a <=> b, b <=> a
h = {a => 1}
p h[b]
p h["aa"]
s = +"é"
s.setbyte(0, 97); s.setbyte(1, 97)
s << "é".b
p s
p ["é".b] == ["é"]
p [["é".b]] == [["é"]]
p ["a".b] == ["a"]
