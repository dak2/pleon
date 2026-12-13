def quote(value)
  "\"" + value.gsub("\"", "\"\"") + "\""
end

puts quote("a\"b\"c")
p "abcb".gsub("b", "[\\0|\\&|\\1|\\`|\\'|\\x|\\\\|]")
p "abc".gsub("", "-")
puts "あい".gsub("", "-")
p "abc".gsub("b", "\\")
p "aaa".gsub("aa", "b")
p "abc".gsub("z", "y")
s = "x".freeze
t = s.gsub("y", "z")
p t.frozen?
p "あ".b.gsub(227.chr, "!")
p "abcb".gsub("b", "\\\\\\0")
begin
  "abc".gsub("b", "\\k<a>")
rescue IndexError => e
  puts e.message
end
p "abc".gsub("z", "\\k<a>")
begin
  "abc".gsub("b", "\\k<a")
rescue RuntimeError => e
  puts e.message
end
p "abc".gsub("b", "\\k")
p "".gsub("", "-")
p "abc".gsub("b", "")
p "あい".gsub("い", "\\`|\\'")
p "あいあ".gsub("あ", "\\&\\&")
p "abc".gsub("b", 255.chr)
p "abc".b.gsub("b", "あ")
begin
  "".gsub("", "\\k<a>")
rescue IndexError => e
  puts e.message
end
a = "abc"
b = a.gsub("z", "y")
p b == a, b.frozen?
b << "!"
p a, b
d = "abc".freeze.gsub("z", "y")
d << "!"
p d
p "あ".b.gsub("z", "y").gsub(227.chr, "!")
