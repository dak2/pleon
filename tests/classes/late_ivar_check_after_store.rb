class StoreCheck
  def initialize(s)
    @step = s
  end

  def f(k)
    r = @total + (@total = k)
    r + @total
  end

  def init(k)
    @total = k
  end

  def g(k)
    r = @total + (init(k); x = @total; x)
    r + @total
  end
end

begin
  p StoreCheck.new(1).f(5)
rescue NoMethodError => e
  p e.message
end
