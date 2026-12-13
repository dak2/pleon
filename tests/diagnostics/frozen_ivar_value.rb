class FrozenIvarValue
  def initialize
    @lut = []
    @b = []
  end

  def setup
    @lut = [1, 2].freeze
  end

  def stored
    y = (@lut = [5].freeze)
    y << 6
  end

  def chained
    @b = @lut = [7].freeze
    @b << 8
  end

  def direct
    (@lut = [9].freeze) << 10
  end

  def statement
    @lut = [3].freeze
    p @lut
  end

  def void_last
    @lut = [4].freeze
    nil
  end
end

o = FrozenIvarValue.new
o.setup
o.stored
o.chained
o.direct
o.statement
o.void_last
