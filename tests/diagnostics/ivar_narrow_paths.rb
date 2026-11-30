class PathBase
  def hit
    zap
  end

  def zap
    0
  end
end

class PathKiller
  def initialize
    $osc.clear
  end
end

class PathOsc < PathBase
  attr_accessor :len

  def initialize
    @len = 1
    @fiber = Fiber.new { clear }
  end

  def yielding
    if @len
      yield
      @len & 7
    end
  end

  def hit
    if @len
      super
      @len & 7
    end
  end

  def proc_call
    f = -> { clear } #: ^() -> Integer
    if @len
      f.call
      @len & 7
    end
  end

  def proc_paren
    f = -> { clear } #: ^() -> Integer
    if @len
      f.()
      @len & 7
    end
  end

  def proc_index
    f = -> { clear } #: ^() -> Integer
    if @len
      f[]
      @len & 7
    end
  end

  def method_object
    m = method(:clear)
    if @len
      m.call
      @len & 7
    end
  end

  def fiber_resume
    if @len
      @fiber.resume
      @len & 7
    end
  end

  def fiber_yield
    if @len
      Fiber.yield 1
      @len & 7
    end
  end

  def sent
    if @len
      send(:clear)
      @len & 7
    end
  end

  def keyword_order
    if @len
      pair(b: clear, a: @len & 7)
    end
  end

  def pair(a:, b:)
    a + b
  end

  def writer
    if @len
      self.len = nil
      @len & 7
    end
  end

  def aliased
    o = self
    if @len
      o.len = nil
      @len & 7
    end
  end

  def multiple
    if @len
      @len, b = nil, 2
      @len & 7
    end
  end

  def global
    if @len
      PathKiller.new
      @len & 7
    end
  end

  def interface
    z = self #: _Clear
    if @len
      z.clear
      @len & 7
    end
  end

  def rescued
    if @len
      begin
        clear
        raise "x"
      rescue
        @len & 7
      end
    end
  end

  def ensured
    if @len
      begin
        clear
      ensure
        @len & 7
      end
    end
  end

  def retried
    n = 0
    if @len
      begin
        @len & 7
        clear
        n += 1
        raise "x" if n < 2
      rescue
        retry
      end
    end
  end

  def until_loop(n)
    if @len
      until n == 0
        @len & 7
        clear
        n -= 1
      end
    end
  end

  def begin_while(n)
    if @len
      begin
        @len & 7
        clear
        n -= 1
      end while n > 0
    end
  end

  def elsif_branch(c)
    if c
      0
    elsif @len
      clear
      @len & 7
    end
  end

  def unless_return
    return 0 unless @len
    clear
    @len & 7
  end

  def merged(c)
    if @len
      if c
        clear
      else
        1
      end
      @len & 7
    end
  end

  def clear
    @len = nil
    0
  end
end

$osc = PathOsc.new

# Names the defs above, so their errors stay errors.
[:aliased, :begin_while, :elsif_branch, :ensured, :fiber_resume, :fiber_yield, :global, :hit, :interface, :keyword_order, :merged, :method_object, :multiple, :proc_call, :proc_index, :proc_paren, :rescued, :retried, :sent, :unless_return, :until_loop, :writer, :yielding].size
