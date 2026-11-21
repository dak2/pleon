class Gauge
  attr_accessor :level, :label

  def initialize
    @level = 1.5
    @label = "a"
  end

  def bump
    self.level *= 2.0
    self.label += "b"
  end
end

class FineGauge < Gauge
  def initialize
    super
    @label = "f"
  end
end

class Box
  def initialize(g)
    @g = g
  end

  def go
    @g.level += 0.25
    @g.label += "c"
  end
end

g = Gauge.new
g.bump
g.level -= 1.0
p g.level
p g.label
f = FineGauge.new
f.level += 1.0
f.label += "!"
f.bump
p f.level
p f.label
Box.new(g).go
p g.level
p g.label
