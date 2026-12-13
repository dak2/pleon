class Pad
  attr_accessor :buttons

  def initialize
    @buttons = 0
  end
end

class Pads
  def initialize
    @pads = [Pad.new, Pad.new]
  end

  def keydown(pad, btn)
    @pads[pad].buttons |= 1 << btn
  end

  def keyup(pad, btn)
    @pads[pad].buttons &= ~(1 << btn)
  end

  def state = @pads.map(&:buttons)
end

pads = Pads.new
pads.keydown(0, 3)
pads.keydown(0, 1)
pads.keydown(1, 2)
p pads.keyup(0, 3)
p pads.state
pad = Pad.new
pad.buttons += 5
pad.buttons *= 3
p pad.buttons
