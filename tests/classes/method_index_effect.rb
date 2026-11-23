class MxCount
  def initialize
    @n = 0
  end

  def tick(k)
    @n += 1
    k
  end

  def n
    @n
  end
end

c = MxCount.new
t = [c.method(:tick)] #: Array[mx_rd]
a = [0, 0]
k = 0
a[t[k][k]] = a[t[k][k]] + 1
puts c.n
p a
