class LiCounter
  attr_reader :count, :rate, :on

  def bump
    @count += 1
    @rate *= 2.0
    @on = !@on
  end

  def reset
    @count = 0
    @rate = 1.0
    @on = false
  end
end

class LiBus
  attr_accessor :apu

  def initialize(size)
    reset
    @ram = [0] * size
  end

  def reset
    @cycles = 0
  end

  def tick
    @cycles += 1
    @apu.step(@cycles)
  end
end

class LiApu
  attr_accessor :total

  def initialize
    @total = 0
  end

  def step(n)
    @total += n
  end
end

c = LiCounter.new
begin
  c.bump
rescue NoMethodError => e
  puts e.message
end
c.reset
c.bump
c.bump
p [c.count, c.rate, c.on]

bus = LiBus.new(4)
begin
  bus.tick
rescue NoMethodError => e
  puts e.message
end
apu = LiApu.new
bus.apu = apu
3.times { bus.tick }
p apu.total
apu.total += 10
p apu.total

objs = []
200.times do |i|
  k = LiCounter.new
  k.reset
  k.bump if i.even?
  objs << k
end
p objs.sum { |k| k.count }
