require_relative "util"

class Tile
  def initialize(side)
    @side = side
  end

  def area
    @side * @side
  end
end

puts doubled(1)
