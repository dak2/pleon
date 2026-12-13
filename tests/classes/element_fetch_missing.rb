class Pair
  def initialize
    @lo = 0
    @hi = 0
  end

  def split(pair)
    @lo, @hi = pair
    @lo + @hi
  end
end

pr = Pair.new
p pr.split([3, 4])
pr.split([1])
