class Tagger
  def initialize(label)
    @label = label
  end

  def tag(value)
    [value, value]
  end
end

def identity(value)
  value
end

def choose_one(first, a, b)
  first ? a : b
end

def repeat_value(value, n)
  out = [value]
  (n - 1).times { out << value }
  out
end

def first_or(items, fallback)
  items.empty? ? fallback : items.fetch(0)
end

def swap_pair(a, b)
  identity([b])
end

puts identity(42)
puts identity("hello")
puts identity(1.5)
puts choose_one(false, 1, 2)
puts choose_one(true, "a", "b")
puts repeat_value(7, 3).fetch(2)
puts repeat_value("x", 2).size
puts first_or([3, 4], 0)
puts first_or([], "none")
puts swap_pair(1, :sym).size
puts Tagger.new("b").tag(9).size
