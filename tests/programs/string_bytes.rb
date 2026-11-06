def sb_xor(a, b)
  out = a.dup
  i = 0
  while i < a.bytesize
    out.setbyte(i, a.getbyte(i) ^ b.getbyte(i))
    i += 1
  end
  out
end

s = "héllo"
puts s.bytesize
puts s.length
puts s.getbyte(1)
puts s.getbyte(-1)
p s.getbyte(9)
p s.bytes
puts s[1, 2]
puts s[5, 1] == ""
p s[6, 1]
puts s[-2, 5]
p s[0, -1]
p s[-9, 1]
abc = "abc"
puts abc[1, 5]
puts abc[3, 1] == ""

t = +"ab"
puts t.setbyte(0, 321)
puts t
t.setbyte(-1, 0xE9)
puts t.length
lit = "xy"
lit.setbyte(0, 65)
puts lit
puts "xy"

x = sb_xor("abcd" * 3, "qrst" * 3)
p x.bytes
puts "ab" * 3
puts ("ab" * 0).length
puts "é" * 2
puts "a" <=> "b"
puts "b" <=> "a"
puts "ab" <=> "a"
puts "a" <=> "a"
puts "a" < "b"
puts "b" <= "a"
puts "0" >= "0"
puts "9" > "10"

begin
  "ab".setbyte(5, 1)
rescue IndexError => e
  puts e.message
end
begin
  "ab".freeze.setbyte(0, 1)
rescue FrozenError => e
  puts e.message
end
begin
  "ab" * -1
rescue ArgumentError => e
  puts e.message
end
begin
  "ab".getbyte(5) + 1
rescue TypeError => e
  puts e.message
rescue NoMethodError => e
  puts e.message
end
