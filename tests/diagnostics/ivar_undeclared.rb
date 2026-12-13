class Pair
  def initialize(a, b)
    @a = a
    @b = b
    @c = "no"
  end

  def sum
    @b = "two"
    @a
  end
end

# Names the defs above, so their errors stay errors.
[:sum].size
