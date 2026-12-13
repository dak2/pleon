class LoopBox
  attr_accessor :v

  def initialize
    @v = 1
  end

  def zap
    0
  end
end

class LoopOsc
  attr_accessor :len

  def initialize
    @len = 1
    @other = 0
  end

  def called_later(n)
    if @len
      i = 0
      while i < n
        @len & 7
        clear
        i += 1
      end
    end
  end

  def called_in_condition
    if @len
      i = 0
      while i < 2 && clear == 0
        @len & 7
        i += 1
      end
    end
  end

  def written_later(n)
    if @len
      i = 0
      while i < n
        @len & 7
        @len = nil
        i += 1
      end
    end
  end

  def target_later(n)
    if @len
      i = 0
      while i < n
        @len & 7
        @len, i = nil, i + 1
      end
    end
  end

  def or_written_later(n)
    if @len
      i = 0
      while i < n
        @len & 7
        @len ||= 2
        i += 1
      end
    end
  end

  def after_inner_loop(n)
    if @len
      i = 0
      while i < n
        j = 0
        while j < n
          @len & 7
          j += 1
        end
        clear
        i += 1
      end
    end
  end

  def trailing(n)
    if @len
      i = 0
      begin
        @len & 7
        clear
        i += 1
      end while i < n
    end
  end

  def after_until(n)
    if @len
      i = 0
      until i >= n
        clear
        i += 1
      end
      @len & 7
    end
  end

  def attribute_written(n)
    if @len
      i = 0
      while i < n
        @len & 7
        self.len = nil
        i += 1
      end
    end
  end

  def proc_called(n)
    f = -> { clear } #: ^() -> Integer
    if @len
      i = 0
      while i < n
        @len & 7
        f.call
        i += 1
      end
    end
  end

  def symbol_passed(n)
    a = [LoopBox.new]
    if @len
      i = 0
      while i < n
        @len & 7
        a.each(&:zap)
        i += 1
      end
    end
  end

  def called_in_block(n)
    if @len
      i = 0
      while i < n
        @len & 7
        [1].each { clear }
        i += 1
      end
    end
  end

  def yielded(n)
    if @len
      i = 0
      while i < n
        @len & 7
        yield
        i += 1
      end
    end
  end

  def generic(x)
    if @len
      i = 0
      while i < 2
        @len & 7
        clear
        i += 1
      end
    end
    x
  end

  def clear
    @len = nil
    0
  end
end

LoopOsc.new.generic(1)

class LoopSkip
  attr_accessor :len

  def initialize
    @len = 1
  end

  def after(n)
    if @len
      i = 0
      while i < n
        clear
        i += 1
      end
      @len & 7
    end
  end

  def predicate(n)
    if @len
      i = 0
      while i < n && clear == 0
        i += 1
      end
      @len & 7
    end
  end

  def nested(n)
    if @len
      i = 0
      while i < n
        j = 0
        while j < n
          clear
          j += 1
        end
        i += 1
      end
      @len & 7
    end
  end

  def read_after_inner(n)
    if @len
      i = 0
      while i < n
        @len & 7
        j = 0
        while j < n
          clear
          j += 1
        end
        i += 1
      end
    end
  end

  def quiet_inner(n)
    if @len
      i = 0
      while i < n
        j = 0
        while j < n
          j += 1
        end
        clear
        i += 1
      end
      @len & 7
    end
  end

  def quiet_then_calling_inner(n)
    if @len
      i = 0
      while i < n
        j = 0
        while j < n
          @len & 7
          j += 1
        end
        k = 0
        while k < n
          clear
          k += 1
        end
        i += 1
      end
    end
  end

  def block_called(n)
    if @len
      i = 0
      while i < n
        [1].each { clear }
        i += 1
      end
      @len & 7
    end
  end

  def loop_in_block(n)
    if @len
      [1].each do
        i = 0
        while i < n
          clear
          i += 1
        end
      end
      @len & 7
    end
  end

  def trailing(n)
    if @len
      i = 0
      begin
        clear
        i += 1
      end while i < n
      @len & 7
    end
  end

  def trailing_predicate(n)
    if @len
      i = 0
      begin
        i += 1
      end while i < n && clear == 0
      @len & 7
    end
  end

  def broken(n)
    if @len
      i = 0
      while i < n
        clear
        break
      end
      @len & 7
    end
  end

  def attribute(n)
    if @len
      i = 0
      while i < n
        self.len = nil
        i += 1
      end
      @len & 7
    end
  end

  def proc_called(n)
    f = -> { clear } #: ^() -> Integer
    if @len
      i = 0
      while i < n
        f.call
        i += 1
      end
      @len & 7
    end
  end

  def symbol_passed(n)
    a = [LoopBox.new]
    if @len
      i = 0
      while i < n
        a.each(&:zap)
        i += 1
      end
      @len & 7
    end
  end

  def yielded(n)
    if @len
      i = 0
      while i < n
        yield
        i += 1
      end
      @len & 7
    end
  end

  def generic(x)
    if @len
      i = 0
      while i < 2
        clear
        i += 1
      end
      @len & 7
    end
    x
  end

  def clear
    @len = nil
    0
  end
end

class LoopTag
  def initialize
    @tag = 1
  end

  def retested(n)
    return unless @tag.is_a?(Integer)
    i = 0
    while i < n
      retag if @tag
      i += 1
    end
    @tag + 1
  end

  def exited
    return unless @tag.is_a?(Integer)
    until @tag
      retag
    end
    @tag + 1
  end

  def compared
    return unless @tag.is_a?(Integer)
    while @tag != nil
      retag
    end
    @tag + 1
  end

  def retag
    @tag = "t"
  end
end

# Names the defs above, so their errors stay errors.
[:after, :after_inner_loop, :after_until, :attribute, :attribute_written, :block_called, :broken, :called_in_block, :called_in_condition, :called_later, :compared, :exited, :loop_in_block, :nested, :or_written_later, :predicate, :proc_called, :quiet_inner, :quiet_then_calling_inner, :read_after_inner, :retested, :symbol_passed, :target_later, :trailing, :trailing_predicate, :written_later, :yielded].size
