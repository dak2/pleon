def sm_build(n, piece)
  s = +""
  i = 0
  while i < n
    s << piece
    i += 1
  end
  s
end

def sm_fresh
  "lit"
end

s = sm_build(3, "ab")
puts s
puts s.length
puts s.frozen?

a = sm_fresh
b = sm_fresh
a << "!"
puts a
puts b

t = "x"
u = t
t << "y" << "z"
puts u

c = +""
c << 104 << 105 << 33
puts c
c << c
puts c

puts "lit".frozen?
puts (+"lit").frozen?
puts (-"lit").frozen?
puts "lit".dup.frozen?
puts :sym.to_s.frozen?
puts "lit".freeze.frozen?

d = "q"
e2 = d.dup
e2 << "r"
puts d
puts e2

w = "ab"
x = w[0]
x << "!"
puts x
puts w

h = {} #: Hash[String, Integer]
k = +"key"
h[k] = 1
k << "2"
puts h["key"]
h.keys.each { |key| puts key.frozen? }
puts h.keys.size
puts k

f = "frozen".freeze
begin
  f << "x"
rescue FrozenError => e
  puts e.message
end
begin
  f << 120
rescue RuntimeError => e
  puts e.class
end
begin
  (+"") << -1
rescue RangeError => e
  puts e.message
end
begin
  (+"") << 0xD800
rescue RangeError => e
  puts e.message
end
puts "#{s}".frozen?
begin
  raise ArgumentError, "bad"
rescue ArgumentError => err
  msg = err.message
  puts msg.frozen?
  msg << "!"
  puts err.message
end
