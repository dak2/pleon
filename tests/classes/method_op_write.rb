require_relative "require/method_op_write_lib"

class HlRegisters
  def initialize
    @h = 0x12
    @l = 0xff
    @reads = 0
  end

  attr_reader :reads

  def hl
    @reads += 1
    (@h << 8) | @l
  end

  def hl=(value)
    @h = (value >> 8) & 0xff
    @l = value & 0xff
  end
end

class HlCpu
  def initialize
    @registers = HlRegisters.new
    @fetched = 0
  end

  attr_reader :fetched

  def registers
    @fetched += 1
    @registers
  end

  def step
    @registers.hl += 1
    @registers.hl -= 0x100
    registers.hl += 2
    self.registers.hl |= 0x8000
  end
end

cpu = HlCpu.new
p cpu.step
p cpu.registers.hl
p cpu.fetched
p cpu.registers.reads

class MowLoud
  def initialize
    @n = 1
  end

  def n
    puts "read"
    @n
  end

  def n=(value)
    puts "write #{value}"
    @n = value
    "ignored"
  end
end

loud = MowLoud.new
x = (loud.n += 10)
p x
y = loud.n **= 2
p y

class MowMixed
  attr_reader :n

  def initialize
    @n = 1
  end

  def n=(value)
    @n = value * 2
  end
end

mixed = MowMixed.new
mixed.n += 1
p mixed.n

class MowBase
  def initialize
    @n = 1
  end

  def n = @n

  def n=(value)
    @n = value
  end
end

class MowChild < MowBase
  def n = @n * 100
end

module MowCounted
  def count = 5

  def count=(value)
    puts "count #{value}"
  end
end

class MowCounter
  include MowCounted
end

counter = MowCounter.new
counter.count += 4
counter.count *= 3

class MowPrivate
  def initialize
    @n = 1
  end

  def bump
    self.n += 1
    self.n *= 5
    n
  end

  private

  def n = @n

  def n=(value)
    @n = value
  end
end

p MowPrivate.new.bump

class MowWide
  def initialize
    @maybe = 1
    @num = 1
  end

  def maybe = @maybe || 0

  def maybe=(value)
    @maybe = value
  end

  attr_reader :num

  def num=(value)
    @num = value
  end
end

wide = MowWide.new
wide.maybe += 1
p wide.maybe
wide.num += 1
wide.num += 0.5
wide.num *= 2
p wide.num

class MowTag
  attr_reader :n

  def initialize
    @n = 0
  end

  def n=(value)
    @n = value
  end
end

class MowList
  def initialize
    @us = [MowTag.new, MowTag.new]
  end

  def bump(i)
    @us[i].n += 5
  end

  def sum = @us.sum(&:n)
end

list = MowList.new
p list.bump(1)
list.bump(1)
p list.sum

class MowText
  def initialize
    @s = "a"
    @n = 1
  end

  def s = @s

  def s=(value)
    @s = value
  end

  def n = @n

  def n=(value)
    @n = value
  end
end

text = MowText.new
text.s <<= "b"
text.s += "c"
text.s *= 2
p text.s
text.n <<= 3
text.n >>= 1
p text.n

class MowCrossFile
  def self.run
    lib = MowLib.new
    lib.v += 3
    lib.v -= 1
    lib.v
  end
end

p MowCrossFile.run

class MowAttr
  attr_accessor :n

  def initialize
    @n = 0
  end
end

class MowAttrLoud < MowAttr
  def n = @n + 1
end

attr = MowAttr.new
attr.n += 1
p attr.n
loud_attr = MowAttrLoud.new
loud_attr.n += 1
p loud_attr.n

def mow_bump(base)
  base.n += 1
  base.n
end

p mow_bump(MowBase.new)
p mow_bump(MowChild.new)
