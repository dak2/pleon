squares = Array.new(4) { |i| i * i }
puts squares
names = Array.new(3) { |i| "n" + i.to_s }
puts names
filled = Array.new(3, "x")
puts filled
nested = Array.new(2) { |i| Array.new(i + 1, i) }
puts nested.fetch(1)
count = 0
Array.new(5) do |i|
  count += 1
  break if i == 2
  i
end
puts count
