# Not a cold body on a fresh object: a loop that stores a slot before it
# reads it finds it unset at the gate and runs the warm checked body.
class LateLazy
  def initialize(step)
    @step = step
  end

  def start
    @scale = 2
    @bias = 1
    @acc = 0
  end

  def run(k)
    i = 0
    while i < k
      @total = 0 if i == 0
      @total += @step * @scale + @bias
      i += 1
    end
    @total
  end

  def sum(k)
    i = 0
    while i < k
      @acc += @scale + @bias
      i += 1
    end
    @acc
  end
end

c = LateLazy.new(3)
c.start
p c.run(3)
p c.run(2)
p c.sum(4)
