class FrozenIvarAlias
  def initialize
    @lut = []
  end

  def run
    @lut = [1, 2].freeze
    t = @lut.each { |x| x }
    t << 3
    u = @lut.each_with_index { |x, i| x + i }
    u.push(4)
    @lut.each { |x| x }
    p @lut
  end
end

FrozenIvarAlias.new.run
