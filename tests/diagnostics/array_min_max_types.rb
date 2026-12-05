class Weight
  def initialize(v)
    @v = v
  end

  def <(other)
    @v < 2
  end
end

n = ARGV.size
s = n == 0 ? nil : 4
p [s, 1].max
p [nil, 1].min
p [1, "a"].max
p [Weight.new(1), Weight.new(2)].max
p [1, 2].max { |a, b| a <=> b }
