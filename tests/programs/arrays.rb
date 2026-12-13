def total(xs)
  sum = 0
  i = 0
  while i < xs.size
    sum += xs.fetch(i)
    i += 1
  end
  sum
end

def squares(out, n)
  i = 1
  while i <= n
    out << i * i
    i += 1
  end
  out
end

def words
  []
end

class Stack
  attr_reader :items

  def initialize
    @items = []
  end

  def push(x)
    @items << x
    self
  end

  def peek
    @items.fetch(-1)
  end
end

xs = [3, 1, 4]
xs << 1
xs.push(5)
puts xs.size
puts total(xs)
puts xs.fetch(0)
puts xs.fetch(-2)
puts xs
puts squares([], 4)
puts words.empty?
names = [] #: Array[String]
names << "ruby" << "rbs"
puts names
puts names.length
s = Stack.new.push(7).push(8)
puts s.peek
puts s.items.size
flags = [true, false]
puts flags.fetch(1)
puts [[1, 2], [], [3]]
grid = [[0, 1], [2, 3]]
puts grid.fetch(1).fetch(0)
