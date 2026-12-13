class Tally
  def initialize
    @count = 0
  end

  def incrementer
    -> { @count += 1 }
  end

  def count
    @count
  end
end

def make_adder(n)
  ->(x) { x + n }
end

def apply_twice(f, x)
  f.call(f.call(x))
end

add3 = make_adder(3)
puts add3.call(4)
puts apply_twice(add3, 1)
square = ->(x) { x * x } #: ^(Integer) -> Integer
puts square.(5)
puts square[6]

total = 0
add = ->(x) { total += x } #: ^(Integer) -> Integer
add.call(5)
add.call(7)
puts total

x = 10
get = -> { x }
x = 20
puts get.call

fs = [] #: Array[^() -> Integer]
[1, 2, 3].each { |i| fs << -> { i * 10 } }
fs.each { |f| puts f.call }

tally = Tally.new
inc = tally.incrementer
inc.call
inc.call
puts tally.count

greet = -> { puts "hi" }
greet.call

nested = ->(a) { ->(b) { a + b } } #: ^(Integer) -> ^(Integer) -> Integer
puts nested.call(1).call(2)

early = ->(n) { return 0 if n < 0; n * 2 } #: ^(Integer) -> Integer
puts early.call(-5)
puts early.call(5)

labels = [] #: Array[^() -> String]
3.times do |i|
  label = "n" + i.to_s
  labels << -> { label }
end
labels.each { |l| puts l.call }
