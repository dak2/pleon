class Gauge
  def initialize
    @n = 0
  end

  def +(x, y = 100)
    @n = x + y
    self
  end

  def level
    @n
  end
end

class Ping
  def +(x)
    Pong.new
  end

  def name
    "ping"
  end
end

class Pong
  def +(x)
    Ping.new
  end

  def name
    "pong"
  end
end

class Dial
  def initialize
    @gauges = [Gauge.new]
    @picks = [Ping.new, Pong.new]
  end

  def read
    @gauges[0] += 5
    @picks[0] += 1
    @gauges.fetch(0).level.to_s + @picks.fetch(0).name
  end

  def turn
    g = Gauge.new
    g += 7
    p = Ping.new #: Ping | Pong
    p += 1
    g.level.to_s + p.name
  end
end

gauges = [Gauge.new]
gauges[0] += 1
puts gauges.fetch(0).level
mixed = [Ping.new, Pong.new] #: Array[Ping | Pong]
mixed[0] += 1
mixed[1] += 1
puts mixed.fetch(0).name
puts mixed.fetch(1).name
puts (mixed[1] += 1).name
by_name = { a: Ping.new } #: Hash[Symbol, Ping | Pong]
by_name[:a] += 1
puts by_name.fetch(:a).name
d = Dial.new
puts d.read
puts d.turn
