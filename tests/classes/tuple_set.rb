class Sprites
  def initialize
    @buffer = (0..3).map { [false, false, 0] }
    @map = [nil] * 4
    @entries = []
  end

  def draw(x, color)
    @map[x] = sprite = @buffer[x]
    sprite[0] = color > 2
    sprite[2] = color
    sprite[1] = !sprite[0]
  end

  def run
    draw(1, 3)
    draw(2, 1)
    p @buffer
    p @map
    e = [10, [1, 2], 3]
    @entries << e
    @entries << e
    @entries.each { |a| a[1] = [a[2]] }
    p @entries
    p e
    c = @entries[0]
    c[2] = 9
    p @entries[1][2]
  end
end

Sprites.new.run
