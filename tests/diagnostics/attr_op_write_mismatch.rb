class OpMismatch
  attr_accessor :n

  def initialize
    @n = 0
  end
end

c = OpMismatch.new
c.n += 1.5
