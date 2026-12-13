N = 3
OFFSETS = [1, 2]
puts N
K = 4

class Pair
  def initialize(a, b)
    @a = a
    @b = b
  end
end

def size
  N + K
end

def offsets
  OFFSETS
end

def calls
  Math.gamma(1.0)
end

def class_call
  Pair.sz
end

def unassigned
  MISSING
end

# Names the defs above, so their errors stay errors.
[:calls, :class_call, :size, :unassigned].size
