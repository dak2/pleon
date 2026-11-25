class MdBox
  def initialize
    @read = method(:peek)
    @size = 1
  end

  def peek(addr)
    addr + @size
  end

  def each_peek
    yield 1
  end

  def opt(a, b = 1)
    a + b
  end

  def pick(name)
    method(name)
  end

  def missing
    method(:nope)
  end

  def blocky
    method(:each_peek)
  end

  def optional
    method(:opt)
  end

  def builtin
    [1].method(:first)
  end
end

class MdTable
  def initialize
    @maybe = [nil] * 2
    @floats = [nil] * 2
  end

  def read(i)
    @maybe[i][i]
  end
end

# Names the defs above, so their errors stay errors.
[:blocky, :builtin, :missing, :optional, :pick, :read].size
