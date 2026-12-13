# A loop over a superclass instance never reads what only a subclass has:
# the slots past the end of the object.
class LateBase
  def initialize(n)
    @n = n
  end

  def run(lim)
    x = self
    return -1 unless x.is_a?(LateDerived)
    i = 0
    s = 0
    while i < lim
      s += @n + x.extra(i)
      i += 1
    end
    s
  end
end

class LateDerived < LateBase
  def setup(z, y, w)
    @z = z
    @y = y
    @w = w
  end

  # Recurses on a path these inputs never take, so release keeps it a call.
  def extra(i)
    return extra(i - 100) + 1 if i > 100

    i + @z.length + @y.length + @w.length
  end
end

p LateBase.new(1).run(10)
d = LateDerived.new(2)
d.setup("ab", "cde", "f")
p d.run(10)
begin
  p LateDerived.new(3).run(10)
rescue NoMethodError => e
  p e.message
end
