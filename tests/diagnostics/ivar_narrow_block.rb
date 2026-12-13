class BlockV
  def initialize(o)
    @o = o
  end

  def zap
    @o.clear
  end
end

class BlockOsc
  def initialize
    @len = 1
  end

  def returned
    if @len
      return twice { @len }
    end
    0
  end

  def builtin_given_object
    a = [BlockV.new(self)]
    if @len
      a.each { |x| x.zap }
      @len & 7
    end
  end

  def proc_pass
    f = ->(x) { clear } #: ^(Integer) -> Integer
    if @len
      [1].each(&f)
      @len & 7
    end
  end

  def proc_times
    f = ->(x) { clear } #: ^(Integer) -> Integer
    if @len
      2.times(&f)
      @len & 7
    end
  end

  def symbol_each
    a = [BlockV.new(self)]
    if @len
      a.each(&:zap)
      @len & 7
    end
  end

  def symbol_map
    a = [BlockV.new(self)]
    if @len
      a.map(&:zap)
      @len & 7
    end
  end

  def called_in_block
    if @len
      [1].each { clear }
      @len & 7
    end
  end

  def written_in_block
    if @len
      [1].each { @len = nil }
      @len & 7
    end
  end

  def twice
    @len = nil
    yield
  end

  def clear
    @len = nil
    0
  end
end

# Names the defs above, so their errors stay errors.
[:builtin_given_object, :called_in_block, :proc_pass, :proc_times, :returned, :symbol_each, :symbol_map, :written_in_block].size
