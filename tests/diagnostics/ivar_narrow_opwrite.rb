class OpV
  def initialize(o)
    @o = o
  end

  def +(n)
    @o.clear
    self
  end

  def []=(i, x)
    @o.clear
  end
end

class OpOsc
  attr_accessor :v

  def initialize
    @len = 1
    @v = OpV.new(self)
  end

  def local
    x = OpV.new(self)
    if @len
      x += 1
      @len & 7
    end
  end

  def ivar
    if @len
      @v += 1
      @len & 7
    end
  end

  def index
    a = [OpV.new(self)]
    if @len
      a[0] += 1
      @len & 7
    end
  end

  def attribute
    if @len
      self.v += 1
      @len & 7
    end
  end

  def in_loop
    x = OpV.new(self)
    more = true
    if @len
      while more
        $seen = @len
        x += 1
      end
    end
  end

  def attribute_target
    o = self
    if @len
      o.len, b = nil, 2
      @len & 7
    end
  end

  def index_target
    x = OpV.new(self)
    if @len
      x[0], b = 1, 2
      @len & 7
    end
  end

  attr_writer :len

  def clear
    @len = nil
    0
  end
end

# Names the defs above, so their errors stay errors.
[:attribute, :attribute_target, :in_loop, :index, :index_target, :ivar, :local].size
