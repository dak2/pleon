class FrozenBase
  def initialize
    @lut = [1, 2].freeze
  end

  def show
    p @lut
  end
end
