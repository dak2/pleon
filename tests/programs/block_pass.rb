def call_both(&blk)
  blk.call(1)
  blk.(2)
  blk[3]
end

def map_all(xs, &f)
  xs.map(&f)
end

def yield_pairs
  yield 1, 2
  yield 3, 4
end

def pass_pairs(&)
  yield_pairs(&)
end

def nest_value(&b)
  b.call(b.call(1))
end

def first_over(limit, &blk)
  [5, 10, 15].each { |x| return x if blk.call(x) > limit }
  0
end

def shadowed(&blk)
  inc = ->(blk) { blk + 1 } #: ^(Integer) -> Integer
  blk.call(inc.call(1))
end

class Coin
  attr_reader :value

  def initialize(value)
    @value = value
  end

  def big?
    @value > 50
  end
end

class Basket
  def initialize
    @items = [3, 1, 2]
  end

  def each(&block)
    @items.each(&block)
  end
end

call_both { |x| puts x }
puts map_all([1, 2, 3]) { |x| x * 10 }
pass_pairs { |a, b| puts a * b }
puts nest_value { |x| x + 5 }
puts first_over(20) { |x| x * 2 }

total = 0
Basket.new.each { |x| total += x }
puts total
Basket.new.each do |x|
  break if x == 1
  puts x
end

double = ->(x) { x * 2 } #: ^(Integer) -> Integer
puts [1, 2, 3].map(&double)
puts map_all([4, 5], &double)
is_odd = ->(x) { x % 2 == 1 } #: ^(Integer) -> bool
puts (1..3).select(&is_odd)

sum = 0
add = ->(x) { sum += x } #: ^(Integer) -> void
[1, 2, 3].each(&add)
Basket.new.each(&add)
puts sum

puts [1, 2, 3].map(&:to_s)
puts [[1], [2, 3]].map(&:size)
coins = [Coin.new(5), Coin.new(70), Coin.new(90)]
puts coins.map(&:value)
puts coins.select(&:big?).size

puts shadowed { |x| x * 10 }
