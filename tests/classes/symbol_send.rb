class SendPad
  def initialize
    @down = 0
    @up = 0
  end

  def keydown(player, b)
    @down += player + b
  end

  def keyup(player, b)
    @up += player * b
  end

  def press(type)
    send(type, 1, 2)
  end

  def report
    "#{@down} #{@up}"
  end
end

def pad_event(pads, type, player)
  pads.send(type, player, 1)
end

def key_word(t)
  case t
  when :keydown then down_word(t)
  else "up"
  end
end

def down_word(t)
  t.to_s
end

def is_down(t)
  if t == :keydown
    down_word(t)
  else
    "not down"
  end
end

pads = SendPad.new
puts pad_event(pads, :keydown, 2)
puts pad_event(pads, :keyup, 3)
puts pads.send(:keydown, 10, 1)
puts pads.public_send(:keyup, 4, 2)
puts pads.press(:keyup)
puts pads.report
puts key_word(:keyup)
puts key_word(:keydown)
puts is_down(:keydown)
puts is_down(:keyup)
