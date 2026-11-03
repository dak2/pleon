class MasgnPair
  attr_accessor :left, :right

  def initialize(left, right)
    @left = left
    @right = right
  end

  def swap
    @left, @right = @right, @left
  end

  def flip
    self.left, self.right = right, left
  end

  def sum
    left + right
  end
end

pair = MasgnPair.new(1, 2)
pair.swap
puts pair.left
pair.flip
puts pair.left
pair.left, pair.right = 10, 20
puts pair.sum
other = MasgnPair.new(0, 0)
other.left, (other.right, extra) = 3, [4, 5]
puts other.sum
puts extra

class MasgnCounter
  attr_reader :count

  def initialize
    @count = nil
  end

  def take(xs)
    @count, = xs
  end
end

c = MasgnCounter.new
c.take([7, 8])
puts c.count.nil?
c.take([])
puts c.count.nil?
