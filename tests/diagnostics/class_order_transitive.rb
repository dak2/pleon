class Outer
  def initialize
    Inner.new
  end
end

Outer.new

class Inner
  def initialize
  end
end
