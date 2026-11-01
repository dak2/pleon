def salute(name, greeting = "Hello", punct: "!")
  "#{greeting}, #{name}#{punct}"
end

def area(w:, h: w)
  w * h
end

def scale(x, by = 2.0)
  x * by
end

def count(from = 0, to:, step: 1)
  n = 0
  i = from
  while i < to
    n += 1
    i += step
  end
  n
end

def noisy(v)
  puts "default #{v}"
  v
end

def choose(a = noisy(1), b: noisy(2))
  a + b
end

def each_step(n, step = 1)
  i = 0
  while i < n
    yield i
    i += step
  end
end

class Spot
  def initialize(x: 0, y: 0)
    @x = x
    @y = y
  end

  def to_s
    "(#{@x}, #{@y})"
  end

  def shift(dx = 1, dy: dx)
    Spot.new(x: @x + dx, y: @y + dy)
  end
end

puts salute("Ruby")
puts salute("Ruby", "Hi")
puts salute("Ruby", punct: "?")
puts salute("Ruby", "Hey", punct: ".")
puts area(w: 3)
puts area(h: 2, w: 5)
puts scale(1.5)
puts scale(1.5, 4.0)
puts count(to: 10)
puts count(5, to: 10, step: 2)
puts choose(10, b: 20)
puts choose(b: 5)
puts choose
puts Spot.new.to_s
puts Spot.new(y: 7).to_s
puts Spot.new(x: 1, y: 2).shift.to_s
puts Spot.new.shift(3).to_s
puts Spot.new.shift(dy: 5).to_s
each_step(5) { |i| puts i }
each_step(6, 3) { |i| puts i }
