# Not a check per read: a loop over late ivars runs without them once they
# are set, and with them while one is still unset.
class LateCounter
  def initialize(step)
    @step = step
  end

  def start
    @total = 0
    @count = 0
  end

  def add(k)
    i = 0
    while i < k
      @total += @step
      @count += 1
      i += 1
    end
    @total + @count
  end
end

c = LateCounter.new(2)
c.start
p c.add(5)
e = LateCounter.new(1)
begin
  e.add(1)
rescue NoMethodError => ex
  p ex.message
end
