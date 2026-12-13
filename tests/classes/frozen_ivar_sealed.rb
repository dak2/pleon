class FrozenIvarSealed
  def initialize
    @lut = [1, 2, 3].freeze
  end

  def show
    @lut.each { |x| p x }
  end

  def sum
    t = @lut
    i = 0
    s = 0
    while i < t.size
      s += t[i]
      p s
      i += 1
    end
    s
  end
end

o = FrozenIvarSealed.new
o.show
p o.sum
