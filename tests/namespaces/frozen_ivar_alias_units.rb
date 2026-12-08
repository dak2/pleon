require_relative "require/frozen_ivar_sealed_base"

# Not sealed: this unit stores an Array it still holds into the base's ivar.
class SealedDerived < SealedBase
  def initialize
    @src = [0]
    super
  end

  def adopt(x)
    @lut = x
    @src = x
  end

  def tick
    @src << 3 if @src.size < 3
  end
end

d = SealedDerived.new
d.adopt([1, 2])
d.scan
