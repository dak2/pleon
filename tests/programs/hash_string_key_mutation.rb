h = { "abc" => 1, "xbc" => 2, "abcd" => 3 }
s = +"abc"
puts h.key?(s)
s.setbyte(0, 120)
puts h.key?(s)
puts h[s]
s.setbyte(0, 97)
puts h.key?(s)
puts h[s]

s.setbyte(0, 0xC3)
puts h.key?(s)
s.setbyte(0, 120)
puts h.key?(s)
s.setbyte(0, 0xC3)
s.setbyte(0, 97)
puts h[s]

s << "d"
puts h[s]
s << "e"
puts h.key?(s)

t = +"abc"
puts h[t]
u = t.dup
u.setbyte(0, 120)
puts h[t]
puts h[u]
t.setbyte(0, 120)
puts h[t]

k = +"abc"
g = {}
g[k] = 1
puts g[k]
k.setbyte(0, 120)
puts g.key?(k)
puts g.key?("abc")
puts g["abc"]
g[k] = 2
puts g.size
puts g["xbc"]

w = +"abc"
3.times do |i|
  w.setbyte(0, 97 + i * 23)
  puts h.key?(w)
  w.setbyte(0, 97)
  puts h.key?(w)
end

pairs = { ["abc", 1] => :a, ["xbc", 1] => :b }
e = +"abc"
p pairs[[e, 1]]
e.setbyte(0, 120)
p pairs[[e, 1]]
e.setbyte(0, 97)
p pairs[[e, 1]]
