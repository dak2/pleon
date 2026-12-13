class SealedBase
  def initialize
    @lut = [1, 2].freeze
  end

  def tick; end

  def scan
    @lut.each do |x|
      p x
      tick
    end
  end
end
