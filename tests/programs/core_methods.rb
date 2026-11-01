puts 12 & 10
puts 12 | 3
puts 12 ^ 10
puts ~5
puts 1 << 10
puts -16 >> 2
puts 5 >> 70
puts -5 >> 70
puts 8 << -2
puts 1 >> -3
puts (1 << 62) >> 61
puts -7.abs
puts 7.abs
puts 4.even?
puts 3.odd?
puts 0.zero?
puts 41.succ
puts 41.next
puts 43.pred

y0 = (1 << 4) - 1
y = 0b0101 & y0
puts (y ^ y0) >> 1

zeros = Array.new(3, 0)
puts zeros
squares = Array.new(4) { |i| i * i }
puts squares
words = Array.new(2) { |i| "w" + i.to_s }
puts words
empty = Array.new #: Array[Integer]
puts empty.size
firsts = Array.new(5) do |i|
  break [9] if i == 3
  i
end
puts firsts

counts = Array.new(3, 0)
[0, 2, 2, 1, 2].each { |i| counts[i] += 1 }
puts counts
counts[-1] *= 10
puts counts[2]

tally = { a: 1, b: 2 }
tally[:a] += 5
tally[:b] -= 2
puts tally[:a]
puts tally[:b]
names = ["x", "y"]
names[1] += "z"
puts names[1]
