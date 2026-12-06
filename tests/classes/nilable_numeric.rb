class Meter
  def initialize
    @fps = nil
    @hist = []
    @n = 0
  end

  def tick
    @n += 1
    @n < 2 ? 0 : 1.0 / @n
  end

  def step
    @fps = tick
    @hist << @fps
  end

  def show
    if @fps
      puts "fps: %.2f" % @fps
      p @fps
      p @fps + 1
    end
    p @fps
    p @hist
  end
end

m = Meter.new
m.show
m.step
m.show
m.step
m.show
x = [1, 2.5, nil]
p x
