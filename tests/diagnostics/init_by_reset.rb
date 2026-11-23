class IrEarly
  def initialize
    peek
    @x = 1
  end

  def peek
    @x + 1
  end
end

class IrHalf
  def initialize(flag)
    setup(flag)
  end

  def setup(flag)
    @y = 1 if flag
  end
end

class IrBlock
  def initialize
    fill
  end

  def fill
    [1].each { |v| @z = v }
  end
end

class IrSelf
  def initialize
    hand
  end

  def hand
    @w = 1
    IrSelf.keep(self)
  end

  def self.keep(o)
    o
  end
end

class IrBase
  def initialize
    reset
  end

  def reset
    @v = 1
  end
end

class IrChild < IrBase
  def reset
    @v = 2
  end
end

class IrChan
  def initialize
    @level = 0
  end

  def reset
    @level = 1 if ready?
  end

  def ready?
    true
  end
end

class IrPulse < IrChan
  def initialize
    super
    reset
    @duty = 2
  end

  def reset
    super
  end

  def ready?
    @duty > 1
  end
end

class IrShape
  def initialize
    @sides = 0
    describe
  end

  def describe
    @sides
  end
end

class IrSquare < IrShape
  def initialize
    super
    @size = 2
  end

  def describe
    @size
  end
end

class IrDefault
  def initialize
    setup
    @x = 1
  end

  def setup(a = @x)
    @y = a + 1
  end
end

class IrDefaultCall
  def initialize
    setup
    @x = 1
  end

  def setup(a = peek)
    @y = a + 1
  end

  def peek
    @x
  end
end

class IrDefaultBase
  def initialize(n = hook)
    n
  end

  def hook
    1
  end
end

class IrDefaultSub < IrDefaultBase
  def initialize
    super()
    @b = "b"
  end

  def hook
    @b.size
  end
end

class IrOrValue
  def initialize
    @c = 5
    setup
  end

  def setup
    @c ||= (@a = "s").size
  end
end

class IrIndexOrValue
  def initialize
    @h = { 1 => 2 }
    setup
  end

  def setup
    @h[1] ||= (@a = "s").size
  end
end

class IrBlockReturn
  def initialize
    [1].each { |v| return if v > 0 }
    @r = 1
  end
end

class IrRecur
  def initialize
    again(1)
  end

  def again(n)
    again(n - 1) if n > 0
  end
end

IrEarly.new
IrHalf.new(true)
IrBlock.new
IrSelf.new
IrChild.new
IrPulse.new
IrSquare.new
