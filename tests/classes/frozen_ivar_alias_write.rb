class FrozenIvarAliased
  def initialize
    @lut = [1, 2, 3].freeze
  end

  def alias_in(x)
    @lut = x
    x << 4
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

o = FrozenIvarAliased.new
o.show
p o.sum
o.alias_in([5, 6])
o.show
p o.sum
