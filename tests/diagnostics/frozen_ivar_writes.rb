class FrozenIvarWrites
  def initialize
    @lut = []
  end

  def run
    @lut = [1, 2].map { |x| x * 2 }.freeze
    @lut << 3
    @lut[0] = 4
    t = @lut
    t.push(5)
    keep(@lut)
    p @lut[1]
  end

  def keep(a)
    p a
  end
end

[:run].size
