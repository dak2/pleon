class Pair
  def initialize(a, b)
    @a = a
    @b = b
  end

  def sum
    hidden + self.hidden
  end

  private

  def secret
    0
  end

  def hidden
    @a
  end
end

p = Pair.new(1, 2)
puts p.hidden
p.initialize(1, 2)
