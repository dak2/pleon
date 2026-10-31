class Counter
  def initialize(start, label)
    @count = start
    @label = label
    @done = false
  end

  def step(by)
    @count += by
    @done = @count >= 10
    self
  end

  def count
    @count
  end

  def done
    @done
  end

  def report
    "#{@label}: #{count}"
  end

  def reset
    restart(0)
  end

  private

  def restart(n)
    @count = n
  end
end

class Vec2
  def initialize(x, y)
    @x = x
    @y = y
  end

  def x
    @x
  end

  def y
    @y
  end

  def add(other)
    Vec2.new(@x + other.x, @y + other.y)
  end

  def dot(other)
    x * other.x + y * other.y
  end
end

c = Counter.new(3, "steps")
while !c.done
  c.step(4)
end
puts c.count
puts c.report
c.reset
puts c.count

v = Vec2.new(1, 2).add(Vec2.new(3, 4))
puts v.x
puts v.y
puts v.dot(Vec2.new(2, -1))
