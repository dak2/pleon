class FrozenIvarHolder
  def initialize
    @a = [1]
  end

  def map(&blk)
    @a
  end

  def add
    @a << 2
  end
end

class FrozenIvarUserMap
  def initialize
    @h = FrozenIvarHolder.new
    @lut = @h.map { |x| x }.freeze
  end

  def run
    @h.add
    p @lut
  end
end

FrozenIvarUserMap.new.run
