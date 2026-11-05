class Vec2
  def initialize(x, y)
    @x = x
    @y = y
  end

  def x
    @x
  end

  def y
    @y
  end

  def add(other)
    Vec2.new(@x + other.x, @y + other.y)
  end

  def dot(other)
    x * other.x + y * other.y
  end

  def later_x
    LATER.x
  end

  def self.later_x
    LATER.x
  end
end

def late_dot
  LATE.dot(ORIGIN_X)
end

def limit
  LIMIT
end

def origin_dot
  ORIGIN_X.dot(ORIGIN_X)
end

SIZE = Integer("4") * 2
LIMIT = 8
ORIGIN_X = Vec2.new(1, 0)
puts SIZE
puts limit
puts origin_dot
begin
  late_dot
rescue NameError => e
  puts e.message
end
LATE = Vec2.new(3, 4)
puts late_dot

begin
  Vec2.new(0, 0).later_x
rescue NameError => e
  puts e.message
end
begin
  Vec2.later_x
rescue NameError => e
  puts e.message
end
LATER = Vec2.new(5, 6)
puts Vec2.new(0, 0).later_x
puts Vec2.later_x
