class FrozenIvarWriter
  attr_writer :lut

  def initialize
    @lut = [1, 2, 3].freeze
  end

  def sum
    t = @lut
    i = 0
    s = 0
    while i < t.size
      s += t[i]
      i += 1
    end
    s
  end
end

o = FrozenIvarWriter.new
p o.sum
a = [10, 20]
o.lut = a
p o.sum
a << 30
a[0] = 1
p o.sum
