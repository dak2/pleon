class Point
  def initialize(x)
    @x = x
  end

  def x
    @x
  end
end

class Holder
  def initialize(p)
    @p = p
    @on = false
  end

  def x
    @p.x
  end

  def point
    @p
  end

  def on
    @on
  end

  def toggle
    @on = !@on
  end
end

h = Holder.new(Point.new(7))
puts h.x
puts h.point.x
puts h.on
h.toggle
puts h.on
