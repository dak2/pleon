class RecheckBase
  def +(n)
    RecheckDerived.new
  end

  def name
    "base"
  end
end

class RecheckDerived < RecheckBase
  def name
    "derived"
  end

  def only
    "only"
  end
end

class RecheckHolder
  def initialize
    @x = RecheckBase.new
    @n = 0
  end

  def reset
    @x = RecheckBase.new
    true
  end

  def noop
    true
  end

  def twice
    reset
    @x += 1
    puts @x.only
    puts @x.only
  end

  def after_call
    reset
    @x += 1
    noop
    puts @x.only
  end

  def after_clearing_call
    reset
    @x += 1
    reset
    @x.only
  rescue NoMethodError
    puts "after_clearing_call"
  end

  def valid_on_declared_type
    reset
    @x += 1
    puts @x.only
    puts @x.only
    reset
    puts @x.name
    y = @x
    puts y.name
  end

  def in_block
    reset
    @x += 1
    [1, 2].each do
      puts @x.only
      noop
    end
  end

  def in_loop
    reset
    @x += 1
    @n = 0
    while @n < 2
      puts @x.only
      noop
      @n += 1
    end
  end

  def in_retry
    reset
    @x += 1
    tries = 0
    begin
      puts @x.only
      raise "again" if (tries += 1) < 2
    rescue RuntimeError
      retry
    end
  end

  def in_rescue
    reset
    @x += 1
    begin
      noop
      raise "r"
    rescue RuntimeError
      puts @x.only
    end
    puts @x.only
  end

  def copied
    reset
    @x += 1
    noop
    y = @x
    puts y.only
  end
end

h = RecheckHolder.new
h.twice
h.after_call
h.after_clearing_call
h.valid_on_declared_type
h.in_block
h.in_loop
h.in_retry
h.in_rescue
h.copied

def rechecked_and_not(x, c) #: (Integer?, bool) -> void
  if x && !(c && (x = nil).nil?) && x & 3 > 0
    puts "and_not"
  end
end

def rechecked_right_side(x, c) #: (Integer?, bool) -> void
  if x && (!c || (x = nil).nil?)
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def rechecked_nothing #: () -> nil
  nil
end

def rechecked_pattern_guard(x, c) #: (Integer?, bool) -> void
  case x
  in Integer if c && (x = rechecked_nothing)
    puts "guarded"
  in Integer
    p x + 3
  else
    puts "else"
  end
rescue NoMethodError => e
  puts e.message
end

def rechecked_when_value(x, c) #: (Integer?, bool) -> void
  case x
  when (c ? ((x = nil) || 100) : 100)
    puts "hundred"
  when Integer
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def rechecked_takes(v) #: (Integer) -> void
  p v + 1
end

def rechecked_argument(x, c) #: (Integer?, bool) -> void
  if x && (!c || (x = nil).nil?)
    rechecked_takes(x)
  end
end

def rechecked_takes_a(v) #: (:a) -> void
  p v
end

def rechecked_symbol(s, c) #: (:a | :b, bool) -> void
  if s == :a && (!c || (s = :b) != :a)
    rechecked_takes_a(s)
  end
end

[false, true].each do |c|
  rechecked_and_not(1, c)
  rechecked_right_side(1, c)
  rechecked_pattern_guard(1, c)
  rechecked_when_value(1, c)
end
rechecked_argument(1, false)
rechecked_symbol(:a, false)
