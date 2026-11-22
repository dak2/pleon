class Span
  def initialize
    @ram = [4, 10, 20]
    @lo = 0
    @hi = 0
    @op = nil
  end

  def pick(a)
    @lo, @hi = a[0], a[1]
    @lo + @hi
  end

  def band(addr)
    @op = @ram[addr]
    case @op
    when 5..15 then "mid"
    when 16..30 then "high"
    else "other"
    end
  end
end

s = Span.new
p s.pick([3, 4])
p s.band(0)
p s.band(1)
p s.band(2)
p s.band(7)
a = [1]
z = 0
lo, z = a
p lo
p z
