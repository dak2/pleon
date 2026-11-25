class LpFloat
  def scale
    @rate * 2.0
  end
end

class LpBase
  attr_reader :count

  def initialize
    @tag = 1
  end

  def bump
    @count += 1
  end
end

class LpSub < LpBase
  def initialize
    @extra = 2
  end

  def sum
    @tag + @extra
  end
end

class LpNone
  def go
    @n += 1
  end
end

class LpTuple
  attr_reader :pair

  def put
    @pair = [1, 2.5]
  end

  def get
    @pair
  end
end

def try(label)
  yield
rescue NoMethodError => e
  puts "#{label}: #{e.message}"
end

try("float") { LpFloat.new.scale }
try("none") { LpNone.new.go }
try("base") { LpBase.new.bump }
s = LpSub.new
try("sub") { s.bump }
try("sum") { puts s.sum }
t = LpTuple.new
t.put
p t.get
p t.pair
