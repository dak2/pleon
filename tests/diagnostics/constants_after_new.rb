class Vec
  def initialize(x)
    @x = x
  end
end

V = Vec.new(1)
LIMIT = 8

def limit
  LIMIT
end

# Names the defs above, so their errors stay errors.
[:limit].size
