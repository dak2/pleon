acc = [0, ""]
5.times do |k|
  s, t = acc
  acc = [s + k, t + k.to_s]
end
p acc

held = [1, "kept"]
junk = [] #: Array[String]
2000.times { |k| junk << "s#{k}" }
p held
puts junk.size

pairs = [] #: Array[[String, Integer]]
pairs << ["b", 2]
pairs.push(["a", 1])
pairs[2] = ["c", 3]
p pairs
p pairs.first
p pairs.last
p pairs.map { |k, v| [v, k] }
p pairs.select { |k, v| v > 1 }
got = pairs.pop
p got
empty = [] #: Array[[String, Integer]]
puts empty.first.nil?
maybe = pairs.first
if maybe
  puts maybe[0]
end

h = {} #: Hash[String, [Integer, Float]]
h["x"] = [1, 2.5]
h["y"] = [3, 4.5]
p h["x"]
p h.fetch("y")
puts h["z"].nil?
h.each { |k, v| p v }

cell = [1, "one"]
bump = -> { cell = [cell[0] + 1, cell[1]] }
bump.call
bump.call
p cell
mk = ->(n) { [n, n * 2] } #: ^(Integer) -> [Integer, Integer]
p mk.call(4)

class TupleBox
  attr_accessor :pair

  def initialize(pair)
    @pair = pair
    @seen = [pair]
  end

  def swap
    a, b = @pair
    @pair = [b, a]
  end
end

box = TupleBox.new([7, 8])
p box.pair
box.pair = [9, 10]
box.swap
p box.pair

nested = [[1, "a"], 2.5]
inner, f = nested
p inner
p f
p nested == [[1, "a"], 2.5]

[pairs.first, empty.first].each do |mixed|
  case mixed
  in [k, n]
    puts "#{k}:#{n}"
  in nil
    puts "none"
  end
end

mixed = [1, "x"] #: [Integer, String] | Integer
ms = [mixed, 5] #: Array[[Integer, String] | Integer]
ms.each do |m|
  case m
  in [n, s]
    puts "#{n}:#{s}"
  in Integer
    puts "int #{m}"
  end
end

moved = [["p", 1], ["q", 2]] #: Array[[String, Integer]]
moved[0] = moved.fetch(1)
p moved
