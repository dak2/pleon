class P
  def name
    "P"
  end

  def +(n)
    C.new
  end
end

class C < P
  def name
    "C"
  end

  def only
    "only"
  end
end

class Parent
  def hook
  end
end

class Reassigned < Parent
  attr_accessor :x

  def initialize
    @x = P.new
    @n = 0
    @o = nil
    @a = [] #: Array[Integer?]
    @a << 1
  end

  def reset
    @x = P.new
    true
  end

  def call
    @x += 1
    reset
    puts @x.name
  end

  def writer(other)
    @x += 1
    other.x = P.new
    puts @x.name
  end

  def proc_call(g)
    @x += 1
    g.call
    puts @x.name
  end

  def hook
    reset
    super
  end

  def method_with_super
    @x += 1
    hook
    puts @x.name
  end

  def each_after_reset
    reset
    yield
  end

  def own_block
    @x += 1
    each_after_reset { puts @x.name }
    puts @x.name
  end

  def builtin_block
    @x += 1
    [1, 2].each do
      puts @x.name
      reset
    end
    puts @x.name
  end

  def inspect
    reset
    "box"
  end

  def implicit
    @x += 1
    p self
    puts @x.name
  end

  def branch
    @x += 1
    if @n == 0
      reset
    end
    puts @x.name
  end

  def loop_body
    @x += 1
    i = 0
    while i < 2
      puts @x.name
      reset
      i += 1
    end
  end

  def loop_condition
    @x += 1
    i = 0
    while i < 2 && reset
      puts @x.name
      i += 1
    end
  end

  def nested_loop
    @x += 1
    i = 0
    while i < 2
      puts @x.name
      j = 0
      while j < 1
        reset
        j += 1
      end
      i += 1
    end
  end

  def post_test_loop
    @x += 1
    i = 0
    begin
      puts @x.name
      reset
      i += 1
    end until i > 1
  end

  def retried
    @x += 1
    i = 0
    begin
      puts @x.name
      i += 1
      raise "again" if i < 2
    rescue
      reset
      retry
    end
  end

  def rescued
    @x += 1
    begin
      reset
      raise "boom"
    rescue
      puts @x.name
    ensure
      puts @x.name
    end
  end

  def ensured
    @x += 1
    begin
      reset
    ensure
      puts @x.name
    end
  end

  def when_value
    @x += 1
    case 0
    when 1, (reset ? 0 : 2)
    end
    puts @x.name
  end

  def pattern_guard
    @x += 1
    case 0
    in Integer if reset && false
    else
      puts @x.name
    end
  end

  def or_write
    @x += 1
    @o ||= (reset ? 1 : 2)
    puts @x.name
  end

  def index_or_write
    @x += 1
    @a[1] ||= (reset ? 1 : 2)
    puts @x.name
  end
end

class Kept
  def initialize
    @x = P.new
    @n = 0
    @o = nil
  end

  def builtins
    @x += 1
    puts 1
    p @n
    [1, 2].each { |i| p i }
    f = -> { puts 2; nil }
    @o ||= 3
    puts @x.only
  end

  def handlers
    @x += 1
    begin
      puts 3
      raise "boom"
    rescue
      puts 4
    ensure
      puts 5
    end
    raise("boom") rescue puts 6
    puts @x.only
  end

  def in_handler
    @x += 1
    begin
      raise "boom"
    rescue
      puts @x.only
    end
  end

  def counting
    @x += 1
    while @n < 2
      raise "too far" if @n > 5
      @n += 1
      puts @n
    end
    puts @x.only
  end
end

def rewritten(x) #: (Integer?) -> void
  if x && (x = x + 1) > 0 && x > 1
    p x & 3
  end
  if x.nil? || (x = x + 1) < 0
    p :no
  else
    p x & 3
  end
end

def rewritten_in_block(x) #: (Integer?) -> void
  if x && [1].all? { |i| x = i; true }
    p x & 3
  end
end

def rewritten_conditionally(x, c) #: (Integer?, bool) -> void
  if x && (c && (x = 7) > 0)
    p x & 3
  end
  if x && (if c then (x = 9) > 0 else true end)
    p x & 3
  end
end

def rewritten_value(x) #: (Integer?) -> void
  a = [] #: Array[Integer?]
  a << nil
  a[0] ||= (x = 5)
  p a[0], x
end

def rewritten_guard(x) #: (Integer?) -> void
  y = 1
  case y
  in Integer if (x = 6) < 0
    p :no
  else
    p x
  end
end

b = Reassigned.new
b.call
b.writer(b)
b.proc_call(-> { b.reset; nil })
b.method_with_super
b.own_block
b.builtin_block
b.implicit
b.branch
b.loop_body
b.loop_condition
b.nested_loop
b.post_test_loop
b.retried
b.rescued
b.ensured
b.when_value
b.pattern_guard
b.or_write
b.index_or_write

k = Kept.new
k.builtins
k.handlers
k.in_handler
k.counting

rewritten(5)
rewritten(nil)
rewritten_in_block(5)
rewritten_conditionally(5, true)
rewritten_conditionally(5, false)
rewritten_value(nil)
rewritten_guard(nil)

def rewritten_in_arm(x) #: (Integer?) -> void
  case x
  in nil
    x = nil
    p :nil
  in Integer
    p x & 3
  end
  case x
  when nil
    x = nil
    p :nil
  when Integer
    p x & 3
  end
end

rewritten_in_arm(5)
rewritten_in_arm(nil)
