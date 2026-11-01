c = {} #: Hash[Integer, String?]
i = 0
while i < 3000
  c[i % 50] = i % 3 == 0 ? nil : "v#{i}"
  i += 1
end

h = { 1 => "a" } #: Hash[Integer, String?]
h[2] = nil
h[3] = "c"
puts h.size
puts h[1]
puts h[2].nil?
puts h[9].nil?
puts h.fetch(2).nil?
puts h.fetch(3)
puts h.fetch(7, "d")
puts h.values
h.each { |k, v| puts k if v }

puts c.size
count = 0
c.each_value { |v| count += 1 if v }
puts count
puts c.fetch(49)
