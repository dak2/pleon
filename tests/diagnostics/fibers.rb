class FdBox
  def initialize
    @f = Fiber.new { 1 }
  end

  def bad_yield
    Fiber.yield
  end

  def bad_value
    Fiber.yield "s"
  end

  def bad_method
    @f.alive?
  end

  def bad_args
    @f.resume(1)
  end

  def two
    Fiber.yield 1, 2
  end
end

g = Fiber.new { 2 }
h = Fiber.new
