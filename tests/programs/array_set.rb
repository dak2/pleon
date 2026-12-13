class Memo
  def initialize
    @slots = []
  end

  def remember(n, value)
    @slots[n] = value
  end

  def recall(n)
    @slots[n]
  end
end

def fib_table(n)
  table = [0, 1]
  i = 2
  while i <= n
    table[i] = table.fetch(i - 1) + table.fetch(i - 2)
    i += 1
  end
  table
end

def count_known(names)
  known = 0
  names.each { |name| known += 1 if name }
  known
end

xs = [1, 2, 3]
xs[0] = 10
xs[-1] = 30
xs[3] = 40
puts xs

puts fib_table(10).last

memo = Memo.new
memo.remember(3, 9)
memo.remember(0, 1)
puts memo.recall(3)
puts memo.recall(1).nil?
puts memo.recall(7).nil?

opts = [1, nil, 3] #: Array[Integer?]
opts[5] = 6
puts opts.size
puts opts
total = 0
opts.each { |o| total += o if o }
puts total
v = opts[1]
puts v.nil?

names = ["a", nil, "c"] #: Array[String?]
names << nil
puts count_known(names)
puts names

words = [] #: Array[String]
words[0] = "x"
words[1] = "y"
puts words
grid = [[0, 0], [0, 0]]
row = grid.fetch(1)
row[1] = 5
puts grid

def set_from_end(a, k)
  i = 1
  while i <= k
    a[-i] = i * 100
    i += 1
  end
  a
end
puts set_from_end([1, 2, 3, 4], 2)
puts set_from_end([1, 2, 3, 4], 4)
