class OpHidden
  def initialize
    @n = 0
  end

  def bump(other)
    self.n += 1
    other.n += 1
  end

  private

  attr_accessor :n
end

c = OpHidden.new
c.bump(OpHidden.new)
