xs = [10, 20, 30]
puts xs[0]
puts xs[2]
puts xs[3]
puts xs[-1]
puts xs[-3]
puts xs[-4]
puts xs.first
puts xs.last

empty = [] #: Array[Integer]
puts empty.first
puts empty.last
puts empty.pop

stack = [1, 2, 3]
total = 0
while (top = stack.pop)
  total += top
end
puts total
puts stack.size
stack << 7
puts stack.last

words = ["a", "bb"]
w = words[1]
puts w.length if w
puts words[5].nil?

flags = [true, false]
puts flags[1]
puts flags[2]

grid = [[1, 2], [3]]
row = grid.last
puts row.size unless row.nil?

def second_or_zero(ys)
  y = ys[1]
  return 0 if y.nil?
  y
end
puts second_or_zero([4, 5])
puts second_or_zero([4])

def even_or_all(ys)
  ys.each { |y| break y if y % 2 == 0 }
end
def show_even(ys)
  r = even_or_all(ys)
  r.is_a?(Integer) ? r : -1
end
puts show_even([1, 4, 6])
puts show_even([1, 3])

hit = 5.times { |k| break k * 10 if k == 7 }
puts hit
miss = 5.times { |k| break if k == 2 }
puts miss.nil?

def each_number(ys)
  ys.each { |y| yield y }
  nil
end

def find_over(ys, limit)
  each_number(ys) { |y| break y if y > limit }
end
puts find_over([1, 8, 3], 5)
puts find_over([1, 2], 5).nil?

def visit(ys)
  ys.each { |y| puts yield(y) }
end

def labels(ys)
  visit(ys) { |y| next nil if y == 0; y + 1 }
end
labels([0, 1])

puts 3.times { break "s" }

class Shelf
  def initialize(n)
    @n = n
  end

  def n
    @n
  end
end

shelves = [Shelf.new(1), Shelf.new(2)]
second = shelves[1]
puts second.n if second
puts shelves[5].nil?
first = shelves.first
puts first.n if first
popped = shelves.pop
puts popped.n if popped
last = shelves.last
puts last.n if last
shelves.pop
puts shelves.pop.nil?
