class ZzCtr
  attr_reader :n

  def initialize
    @n = 0
  end

  def [](i)
    @n += 1
    i
  end
end

class ZzNum
  attr_reader :n

  def initialize
    @n = 0
  end

  def +(other)
    @n += 1
    other
  end
end

a = [1, 2, 3]
c = ZzCtr.new
a[c[1]] = a[c[1]] + 1
p a
p c.n
b = [1, 2, 3]
n = ZzNum.new
b[n + 1] = b[n + 1] * 5
p b
p n.n
