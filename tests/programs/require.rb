require_relative "require/tile"
require_relative "require/hello"

tile = Tile.new(3)
puts tile.area
puts hello_to("pleon")
puts doubled(tile.area)
