class FrozenTwice
  def initialize
    @lut = [1, 2].freeze
  end

  def reset(flag)
    if flag
      @lut = [3].freeze
    else
      @lut = [4, 5].map { |x| x + 1 }.freeze
    end
  end

  def show
    p @lut
  end
end

class FrozenTwiceChild < FrozenTwice
  def again
    @lut = [8, 9].freeze
  end
end

a = FrozenTwice.new
a.show
a.reset(true)
a.show
a.reset(false)
a.show
c = FrozenTwiceChild.new
c.again
c.show
