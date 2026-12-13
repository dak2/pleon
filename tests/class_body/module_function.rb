module Palette
  def self.size = 4

  module_function

  def scale(n) = n * size

  def table = [scale(1), scale(2)]
end

p Palette.table
p Palette.scale(3)
