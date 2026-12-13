def fallback_grow
  xs = [1, "a"]
  xs << 2
  xs.push("b")
  xs.size
end

puts fallback_grow

row = [1, "x", :y]
row.each { |v| puts v }
i = 2
puts row[i]
row[0] = "z"
puts row[0]

names = ["a", nil, "c"]
puts names.size
puts names[1].nil?

pair = [1, "one"]
k, v = pair
puts k
puts v
