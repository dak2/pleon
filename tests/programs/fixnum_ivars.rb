class FiVec
  attr_reader :x, :y

  def initialize(x, y)
    @x = x
    @y = y
  end

  def length_sq
    @x * @x + @y * @y
  end

  def dot(other)
    @x * other.x + @y * other.y
  end
end

class FiOpen
  def initialize(x)
    @x = x
  end

  def square
    @x * @x
  end
end

class FiCounter
  attr_reader :value

  def initialize
    @value = 0
    @step = 3
  end

  def increment
    @value = @value + @step
  end
end

class FiAccessor
  attr_accessor :n

  def initialize
    @n = 1
  end

  def twice
    @n * 2
  end
end

class FiBig
  def initialize(x)
    @x = x
  end

  def square
    @x * @x
  end
end

a = FiVec.new(3, 4)
b = FiVec.new(-1, 2)
p a.length_sq
p a.dot(b)
p FiOpen.new(2).square
p FiOpen.new("4611686018427387903".to_i).square
c = FiCounter.new
5.times { c.increment }
p c.value
d = FiAccessor.new
d.n = 4611686018427387903
p d.twice
p FiBig.new(4611686018427387903).square
