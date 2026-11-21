class OpBase
  attr_accessor :n

  def initialize
    @n = 0
  end
end

class OpLoud < OpBase
  def n = @n + 1
end

c = OpBase.new
c.n += 1
p c.n
p OpLoud.new.n
