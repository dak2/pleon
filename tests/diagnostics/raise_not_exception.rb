raise Integer, "bad"
raise Pair
raise Pair, "bad"

class Pair
  def initialize(a, b)
    @a = a
    @b = b
  end
end
