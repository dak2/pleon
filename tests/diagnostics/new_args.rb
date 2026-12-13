class Pair
  def initialize(a, b)
    @a = a
    @b = b
  end

  def sum
    @a + @b
  end
end

Pair.new(1)
Pair.new(1, "2")
puts Pair.new(1, 2)
Pair.new(1, 2).nope
