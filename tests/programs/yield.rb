def each_item(xs)
  i = 0
  while i < xs.size
    yield xs.fetch(i)
    i += 1
  end
end

def twice
  yield 1
  yield 2
end

def transform(x)
  yield(x) * 2
end

def find_first(xs)
  xs.each { |x| return x if yield(x) }
  -1
end

# A block that yields runs the outer method's block.
def shifted(xs)
  each_item(xs) { |x| yield x + 100 }
  nil
end

def stop_early(xs)
  each_item(xs) { |x| return x * 10 if x > 1 }
  0
end

def ends_nil
  yield 9
end

sum = 0
each_item([1, 2, 3]) { |x| sum += x }
puts sum
twice { |n| puts n }
puts transform(5) { |v| v + 1 }
puts find_first([1, 4, 6]) { |x| x % 2 == 0 }
puts find_first([1, 3]) { |x| x > 5 }
shifted([1, 2]) { |v| puts v }
puts stop_early([1, 2, 3])

class Bag
  def initialize(items)
    @items = items
  end

  def each_item
    @items.each { |x| yield x }
    self
  end

  def total
    t = 0
    each_item { |x| t += x }
    t
  end
end

bag = Bag.new([5, 6, 7])
puts bag.total
labels = [] #: Array[String]
bag.each_item { |x| labels << "i#{x}" }
puts labels
ends_nil { |v| puts v }
