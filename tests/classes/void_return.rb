class VoidSink
  def initialize
    @n = 0
  end

  def put(v)
    @n += v
  end

  def route(v)
    return put(v) if v > 2
    puts "small"
  end

  def n = @n
end

s = VoidSink.new
s.route(1)
s.route(5)
p s.n
