SIZE = 3
NAME = "pleon"
LIMITS = [1, 2] #: Array[Integer]

puts SIZE * 2
puts NAME
grid = Array.new(SIZE) { |i| i + SIZE }
puts grid
SIZE.times { |i| puts LIMITS.size + i }
total = 0
i = 0
while i < SIZE
  total += SIZE
  i += 1
end
puts total
