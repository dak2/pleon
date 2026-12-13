p "a,b,,".split(",")
p ",a".split(",")
p "".split(",")
p "  a  b \n c ".split(" ")
p "abc".split("")
chars = "héllo".split("")
puts chars.size
puts chars[1]
p "a--b--".split("--")
p "abc".split("x")
parts = "x,y".split(",")
parts[0] << "!"
p parts

p " \t a b \n".strip
p "  ab ".lstrip
p " ab  ".rstrip
p "".strip
p "ab".strip
s = "  q  ".strip
s << "r"
p s

p "héllo".index("l")
p "héllo".index("l", 3)
p "abc".index("")
p "abc".index("", 3)
p "abc".index("", 4)
p "abc".index("c", -1)
p "abc".index("a", -5)
p "abc".index("z")
at = "key: value".index(":")
if at != nil
  p at + 1
end

p " -12_3abc".to_i
p "+5".to_i
p "abc".to_i
p "1__2".to_i
p "0x1f".to_i
p "_1".to_i

p "abc".start_with?("ab")
p "abc".start_with?("b")
p "abc".end_with?("bc")
p "abc".end_with?("abcd")
p "abc".start_with?("")
p "é".end_with?("é")
