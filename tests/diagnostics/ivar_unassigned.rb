class Pair
  def initialize(a, b)
    @a = a
    if a > b
      @b = b
    end
  end
end

class Bare
  def initialize
    return if false
    @n = 1
  end
end
