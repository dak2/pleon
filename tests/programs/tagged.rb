def bare_return(b)
  return if b
  1
end

def bare_in_loop(n)
  i = 0
  while i < 10
    return if i == n
    i += 1
  end
  i
end

def each_maybe(n)
  yield nil
  yield n
end

def classify(n)
  if n == 0
    nil
  elsif n == 1
    7
  else
    n > 5
  end
end

def neg_label(n)
  unless n > 0
    "neg"
  end
end

class Cell
  attr_accessor :count, :flag

  def initialize
    @count = nil
    @flag = nil
  end

  def n
    @n
  end

  def set_n(v)
    @n = v
  end

  def clear_n
    @n = nil
  end

  def ok
    @ok
  end

  def set_ok(v)
    @ok = v
  end
end

def pointer_union(b)
  return Cell.new if b
  3
end

def walk(n)
  x = nil #: Integer?
  i = 0
  while i < n
    x = i
    i += 1
  end
  x
end

puts bare_return(true).nil?
puts bare_return(false)
puts bare_in_loop(3).nil?
puts bare_in_loop(20)

each_maybe(4) { |v| puts v.nil? }

c = Cell.new
puts c.n.nil?
puts c.ok.nil?
c.set_n(5)
c.set_ok(false)
puts c.n
puts c.ok
c.clear_n
puts c.n.nil?
puts c.count.nil?
c.count = 9
c.flag = true
puts c.count
puts c.flag

puts classify(0).nil?
puts classify(1)
puts classify(9)
puts classify(2)
puts neg_label(-1)
puts neg_label(1).nil?
puts walk(0).nil?
puts walk(4)
puts pointer_union(true).nil?
