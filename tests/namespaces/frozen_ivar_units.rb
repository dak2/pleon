require_relative "require/frozen_ivar_base"

class FrozenDerived < FrozenBase
  def again
    @lut = [3, 4].freeze
  end
end

d = FrozenDerived.new
d.show
d.again
d.show
