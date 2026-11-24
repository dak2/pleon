class DbConf
  attr_reader :mode

  def initialize
    @mode = nil
  end
end

class DbRunner
  def initialize(conf, argv)
    @conf = conf
    @argv = argv
  end

  def run
    if @conf.mode
      Missing.start(mode: @conf.mode.to_sym)
    end
    opt = @argv
    x = opt.is_a?(String) ? opt.size : -1
    y = if opt.is_a?(Hash) then opt[:a] else opt.size end
    p x, y
  end
end

DbRunner.new(DbConf.new, ["a", "b"]).run

class DbTyped
  def initialize
    @m = nil
    @o = nil
  end

  def val
    if @m then 1 end
  end

  def early
    return (1 if @m)
  end

  def pick(n)
    if @m then 0 else n end
  end

  def pick_elsif(n)
    if n.is_a?(String)
      0
    elsif @m
      1
    else
      n
    end
  end

  def take(v)
    v
  end

  def run
    p val, early
    @o = if @m then 3 end
    p @o
    @o = (@m ? 1 : nil)
    p take(@m ? 0 : 7), pick(4), pick_elsif(5)
    f = -> { if @m then 1 end } #: ^() -> Integer?
    p f.call
    x = (1 if @m)
    p x
    x = 2
    p x
    p [1, 2].map { |v| @m ? v : nil }
    h = { a: (@m ? 1 : nil) }
    h[:a] = 4
    p h
    y = if @m then 1 else nil end
    p y
  end
end

DbTyped.new.run

class DbSkipped
  def initialize
    @m = nil
    @o = nil
  end

  def val
    if @m then Missing.value end
  end

  def early
    return (Missing.value if @m)
  end

  def pick(n)
    if @m then Missing.value else n end
  end

  def pick_nested(n)
    if @m
      if n then Missing.value else 0 end
    else
      n
    end
  end

  def pick_elsif(n)
    if n.is_a?(String)
      n.missing
    elsif @m
      Missing.value
    else
      n
    end
  end

  def modifier
    Missing.value if @m
    @o
  end

  def run
    p val, early, modifier
    @o = if @m then Missing.value end
    p @o
    p pick(4), pick_nested(5), pick_elsif(6)
    f = -> { if @m then Missing.new end } #: ^() -> Integer?
    p f.call
  end
end

DbSkipped.new.run
