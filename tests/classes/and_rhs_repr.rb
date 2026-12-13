class AndRhs
  def initialize
    @u = false
  end

  def set(a, b)
    @u = a && b
    p @u
  end

  def self.go(flag)
    x = flag && "s"
    y = flag && :s
    z = flag && [1, 2]
    p x, y, z
  end
end
AndRhs.go(true)
AndRhs.go(false)
r = AndRhs.new
r.set(true, [3])
r.set(false, [3])
r.set(true, false)
