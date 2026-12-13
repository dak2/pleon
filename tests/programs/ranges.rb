class Span
  def initialize(range)
    @range = range
  end

  def total
    sum = 0
    @range.each { |i| sum += i }
    sum
  end

  def covers?(n)
    @range.include?(n)
  end
end

def grade(score)
  case score
  when 90..100 then "A"
  when 70...90 then "B"
  else "C"
  end
end

def evens_upto(n)
  (1..n).select { |i| i % 2 == 0 }
end

total = 0
(1..10).each { |i| total += i }
puts total
(0...3).each { |i| puts i }
(5..1).each { |i| puts i }
(1..10).step(3) { |i| puts i }

r = 2..5
puts r.first
puts r.last
puts r.size
puts r.sum
puts r.include?(5)
puts r.include?(6)
puts r.exclude_end?
half = 2...5
puts half.size
puts half.exclude_end?
empty = 3..1
puts empty.size
puts empty.sum
puts((1..4).to_a)
puts((1..4).map { |i| i * i })
puts evens_upto(9)
puts((1...4).sum)

span = Span.new(1..100)
puts span.total
puts span.covers?(100)
puts Span.new(1...100).covers?(100)

puts grade(95)
puts grade(70)
puts grade(10)

kept = (1..3).each { |i| i }
puts kept.last
(1..100).each do |i|
  if i * i > 50
    puts i
    break
  end
end

top = 9223372036854775807
(top - 1..top).step(5) { |i| puts i }
(top - 10..top).step(4) { |i| puts i }
