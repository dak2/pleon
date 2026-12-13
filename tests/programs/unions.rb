def find_word(i)
  return "zero" if i == 0
  if i == 1
    "one"
  end
end

def describe(v)
  v
end

def pick_value(b)
  if b
    1
  else
    false
  end
end

def big
  4611686018427387903 + 1
end

class Chain
  attr_reader :value
  attr_accessor :next_node

  def initialize(value)
    @value = value
    @next_node = nil
  end

  def caption
    @caption
  end

  def tag(s)
    @caption = s
  end
end

puts find_word(0)
puts find_word(1)
puts find_word(2)
puts find_word(2).nil?
puts find_word(1).nil?
puts describe(42)
puts describe("str")
puts describe(nil)
puts describe(nil).nil?
puts pick_value(true)
puts pick_value(false)
puts big
puts describe(-4611686018427387905)
puts describe(-4611686018427387904)
x = nil #: Integer?
puts x.nil?
x = 7
puts x
n = Chain.new(1)
puts n.next_node.nil?
n.next_node = Chain.new(2)
puts n.next_node.nil?
puts n.caption.nil?
n.tag("first")
puts n.caption
y = if n.value > 0 then "pos" end
puts y
z = n.value > 5 ? 10 : nil
puts z.nil?
puts [1, 2].nil?
puts nil.nil?
