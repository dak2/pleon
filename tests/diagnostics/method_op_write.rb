class MowBad
  def initialize
    @n = 1
    @a = [1]
    @s = "a"
  end

  def n
    yield
    @n
  end

  def n=(value)
    @n = value
  end

  def w = @n

  def w=(value)
    @n = value + yield
  end

  def ro = @n

  def opt = @n

  def opt=(value, extra = 1)
    @n = value
  end

  def arg(i) = @n

  def arg=(value)
    @n = value
  end

  def a = @a

  def a=(value)
    @a = value
  end

  def s = @s

  def s=(value)
    @s = value
  end
end

bad = MowBad.new
bad.n += 1
bad.w += 1
bad.ro += 1
bad.opt += 1
bad.arg += 1
bad.missing += 1
bad.a <<= 3
bad.s %= [1]
