class Vec2
  def initialize(x, y) = (@x = x; @y = y)

  def x = @x

  def y = @y
end

vec = Vec2.new(1, 2)
puts vec.x + vec.y
x = (y = 3; y * 4)
puts x
puts (puts "side"; 7)
