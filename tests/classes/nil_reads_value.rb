class Writes
  def initialize
    @a = @b = 0
    @s = nil
  end

  def show
    p(@a = nil)
    w = @b = nil
    p w
    v = (@a = @b = nil)
    p v
    y = [@a = nil]
    p y
    z = [@a = @s = nil]
    p z
    @s = @a = @b = nil
    p @s, @a, @b
  end
end

class Slices
  def initialize(buf)
    @rows = (0...2).map { buf[0, 2] }
    @lit = [buf[1, 2]]
    @twice = [buf[0, 1]] * 2
  end

  def show
    p @rows, @lit, @twice
  end
end

Writes.new.show
Slices.new([1, 2, 3]).show
