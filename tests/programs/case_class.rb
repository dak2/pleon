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

def when_kind(v)
  case v
  when Integer then v + 1
  when String then v.length
  when nil then -1
  else 0
  end
end

def when_total(v)
  case v
  when Integer, String
    1
  else
    v.nil? ? 2 : 3
  end
end

def when_exhaustive(v)
  case v
  when Integer then v * 2
  when String then v.length
  end
end

def when_shape(s)
  case s
  when WhenCircle then s.radius
  when WhenSquare then s.area
  else -1
  end
end

def when_maybe(s)
  case s
  when WhenSquare then s.area
  when NilClass then 0
  end
end

puts when_kind(4)
puts when_kind("abc")
puts when_kind(nil)
puts when_total(1)
puts when_total(nil)
puts when_exhaustive(21)
puts when_exhaustive("xyz")
puts when_shape(WhenCircle.new(3))
puts when_shape(WhenSquare.new(4))
puts when_shape(WhenShape.new)
puts when_maybe(WhenSquare.new(5))
puts when_maybe(nil)
x = [1, 2].first
case x
when Integer
  puts x + 10
end
