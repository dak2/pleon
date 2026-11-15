BIG = "4611686018427387903".to_i

class FiReinit
  def initialize(x)
    @x = x
  end

  def reset(v)
    initialize(v)
  end

  def sq
    @x * @x
  end

  def inc
    @x + 1
  end
end

class FiBlockParam
  def initialize(x)
    @x = x
    [4611686018427387903].each { |x| @x = x }
  end

  def sq
    @x * @x
  end

  def inc
    @x + 1
  end
end

class FiLambdaParam
  def initialize(x)
    @x = x
    f = ->(x) { @x = x } #: ^(Integer) -> Integer
    f.call(4611686018427387903)
  end

  def sq
    @x * @x
  end

  def inc
    @x + 1
  end
end

class FiParent
  def initialize(x)
    @x = x
  end

  def inc
    @x + 1
  end
end

class FiChild < FiParent
  def bump
    @x = 4611686018427387903
  end
end

class FiBlockNew
  def initialize(x)
    @x = x
  end

  def inc
    @x + 1
  end
end

a = FiReinit.new(1)
a.reset(BIG)
p a.sq
p a.inc
b = FiBlockParam.new(1)
p b.sq
p b.inc
c = FiLambdaParam.new(1)
p c.sq
p c.inc
d = FiChild.new(1)
d.bump
p d.inc
e = FiBlockNew.new(1)
p e.inc
f = [BIG].map { |v| FiBlockNew.new(v) }
p f[0].inc
g = ->(v) { FiBlockNew.new(v) } #: ^(Integer) -> FiBlockNew
p g.call(BIG).inc
