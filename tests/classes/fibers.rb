class FbClock
  attr_reader :hclk, :frames

  def initialize(limit)
    @limit = limit
    @hclk = 0
    @target = 0
    @frames = 0
    @fiber = nil
  end

  def run(target)
    @fiber ||= Fiber.new do
      main_loop
      :done
    end
    @target = target
    @fiber.resume
  end

  def main_loop
    while @hclk < @limit
      wait_one_clock
      wait_frame if @hclk % 5 == 0
    end
  end

  def wait_one_clock
    @hclk += 1
    Fiber.yield if @target <= @hclk
  end

  def wait_frame
    @frames += 1
    Fiber.yield true
  end
end

class FbWords
  def initialize(n)
    @fiber = Fiber.new do
      words = []
      n.times do |i|
        words << "w#{i}"
        Fiber.yield words.size
      end
      words.join(",").size
    end
  end

  def step
    @fiber.resume
  end
end

def fb_counter(start)
  n = start
  Fiber.new do
    3.times do
      n += 1
      Fiber.yield n
    end
    n * 100
  end
end

def fb_raiser
  Fiber.new { raise ArgumentError, "inside the fiber" }
end

c = FbClock.new(12)
p c.run(3)
p c.hclk
p c.run(100)
p c.hclk
p c.run(100)
p c.run(100)
p [c.hclk, c.frames]
begin
  c.run(100)
rescue FiberError => e
  puts e.message
end

begin
  Fiber.yield 1
rescue FiberError => e
  puts e.message
end

f = fb_counter(10)
p [f.resume, f.resume, f.resume, f.resume]

r = fb_raiser
begin
  r.resume
rescue ArgumentError => e
  puts "rescued: #{e.message}"
end
begin
  r.resume
rescue FiberError => e
  puts e.message
end

w = FbWords.new(300)
junk = []
last = nil #: fb_value
301.times do
  last = w.step
  junk << ("x" * 100) + "y"
end
p last
p junk.size

done = 0
2000.times do
  g = fb_counter(0)
  4.times { g.resume }
  done += 1
end
p done
