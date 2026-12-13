class Pebble
  def weight = 3
end

class Brick
  def weight = 9
  def stones = 4
end

class Scale
  def initialize(item)
    @item = item
  end

  def reading = @item.weight
end

def heaviest(a, b)
  a.weight > b.weight ? a : b
end

def maybe(w)
  if w
    w.weight
  else
    -1
  end
end

def brick_or_other(w)
  if w.is_a?(Brick)
    "brick #{w.stones}"
  else
    "other"
  end
end

puts Scale.new(Brick.new).reading
puts Scale.new(Pebble.new).reading
puts heaviest(Pebble.new, Brick.new).weight
puts maybe(Pebble.new)
puts maybe(nil)
puts brick_or_other(Brick.new)
puts brick_or_other(Pebble.new)
