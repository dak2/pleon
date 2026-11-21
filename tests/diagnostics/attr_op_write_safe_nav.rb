class OpSafeNav
  attr_accessor :n

  def initialize
    @n = 0
  end
end

c = OpSafeNav.new
c&.n += 1
