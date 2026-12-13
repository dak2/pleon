class WhenShape
  def area
    0
  end
end

class WhenSquare < WhenShape
  def initialize(side)
    @side = side
  end

  def area
    @side * @side
  end
end

class WhenCircle < WhenShape
  def initialize(r)
    @r = r
  end

  def radius
    @r
  end
end

def ta_measure(s)
  case s
  when WhenSquare then s.area
  when WhenCircle then s.radius
  else 0
  end
end

def ta_first(xs) = xs.first || -1

p ta_measure(WhenSquare.new(4))
p ta_measure(WhenCircle.new(3))
p ta_first([4, 5])
p ta_first([])
