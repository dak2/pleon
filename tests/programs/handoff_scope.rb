class HsRng
  def initialize
    @s = 4611686018427387
  end

  def next(i)
    if i == 0
      (@s * @s) % 1000
    else
      @s % 1000
    end
  end
end

class HsSim
  def initialize
    @rng = HsRng.new
    @w = 3
  end

  def run(n)
    sum = 0
    i = 0
    while i < n
      r = @rng.next(i)
      j = 0
      while j < 20
        sum = sum + ((r ^ j) & 255) + @w
        j += 1
      end
      i += 1
    end
    sum
  end
end

class HsLevar
  attr_accessor :levar

  def initialize
    @levar = 1
  end

  def bump(x)
    i = 0
    while i < 2
      x = x + 1
      i += 1
    end
    x
  end

  def run(n)
    sum = 0
    i = 0
    while i < n
      sum += bump(levar)
      i += 1
    end
    sum
  end
end

class HsPing
  attr_accessor :step

  def initialize
    @step = 4611686018427387900
  end

  def bump(x)
    i = 0
    while i < 2
      x = x + 1
      i += 1
    end
    x
  end

  def ping(depth, x)
    return x if depth == 0
    i = 0
    while i < 2
      x = bump(x + step) - step
      i += 1
    end
    pong(depth - 1, x)
  end

  def pong(depth, x)
    i = 0
    while i < 2
      x = bump(x + step) - step
      i += 1
    end
    ping(depth, x)
  end
end

p HsSim.new.run(5)
p HsLevar.new.run(5)
p HsPing.new.ping(3, 1)
