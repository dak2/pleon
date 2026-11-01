class Shape
  attr_reader :name

  def initialize(name)
    @name = name
  end

  def area
    0
  end

  def describe
    "#{name}: #{area}"
  end

  def sides
    0
  end
end

class Rect < Shape
  attr_reader :w, :h

  def initialize(w, h)
    @w = w
    @h = h
    super("rect")
  end

  def area
    w * h
  end

  def sides
    4
  end
end

class Square < Rect
  def initialize(side)
    super(side, side)
  end

  def describe
    "square " + super
  end
end

class Tri < Shape
  def initialize(base, height)
    @base = base
    @height = height
    super("tri")
  end

  def area
    @base * @height / 2
  end

  def sides
    super + 3
  end
end

def shape_kind(s)
  if s.is_a?(Rect)
    "rect-like #{s.w}"
  else
    "other"
  end
end

shapes = [Shape.new("dot"), Rect.new(2, 3), Square.new(4), Tri.new(6, 5)] #: Array[Shape]
total = 0
shapes.each do |s|
  puts s.describe
  total += s.area
end
puts total
puts Square.new(3).sides
puts Rect.new(1, 7).area
shapes.each { |s| puts shape_kind(s) }
puts Square.new(2).is_a?(Shape)
puts shapes[1].is_a?(Square)
