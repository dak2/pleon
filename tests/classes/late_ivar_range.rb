# Not a range that admits the hole: a slot the loop's gate found set is a fixnum.
class LateRange
  def start
    @lo = 3
    @hi = 7
  end

  def run(k)
    i = 0
    s = 0
    while i < k
      s += @lo + @hi
      i += 1
    end
    s
  end
end

r = LateRange.new
r.start
p r.run(4)
