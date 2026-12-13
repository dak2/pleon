xs = [1.5, 2.25, -0.5]
puts xs
puts xs[1]
puts xs.first + xs.last
xs << 4.0
xs[0] = 0.125
xs[1] += 1.0
puts xs
grid = Array.new(2) { |i| Array.new(3, i * 0.5) }
grid.fetch(1)[2] *= 3.0
puts grid
doubled = xs.map { |x| x * 2 }
puts doubled
sum = 0.0
xs.each { |x| sum += x }
puts sum
weights = { a: 0.5, b: 1.5 }
weights[:a] += 0.25
puts weights[:a]
puts weights.values
puts weights.delete(:b)
