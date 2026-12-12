class IvarHoist
  def initialize(n)
    @xs = Array.new(n) { |i| i * 3 }
    @k = 2
  end

  def scan(t, i)
    while i < @xs.size
      return i if @xs[i] >= t
      i += 1
    end
    -1
  end

  def grow(n)
    i = 0
    while i < n
      @xs = @xs + [i]
      i += 1
    end
    @xs.size
  end

  def bump
    @k += 1
  end

  def through_call(n)
    total = 0
    i = 0
    while i < n
      total += @k
      bump
      i += 1
    end
    total
  end

  def nested(n)
    total = 0
    i = 0
    while i < n
      j = 0
      while j < @xs.size
        total += @xs[j] * @k
        j += 1
      end
      i += 1
    end
    total
  end
end

h = IvarHoist.new(5)
p h.scan(7, 0)
p h.scan(100, 0)
p h.scan(0, 9)
p h.nested(3)
p h.grow(2)
p h.scan(1, 5)
p h.through_call(3)
p h.nested(0)
