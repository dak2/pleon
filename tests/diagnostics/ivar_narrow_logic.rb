class LogicOsc
  def initialize
    @len = 1
  end

  def if_and
    if @len && clear == 0
      @len & 7
    end
  end

  def and_expr
    return 7 if @len && clear == 0 && (@len & 3) == 3
    0
  end

  def or_return
    return 0 if @len.nil? || clear != 0
    @len & 7
  end

  def while_and
    while @len && clear == 0
      @len & 7
    end
  end

  def ternary_and
    (@len && clear == 0) ? @len & 7 : 0
  end

  def written
    if @len && (@len = nil).nil?
      @len & 7
    end
  end

  def local
    x = @len
    return 7 if x && (x = nil).nil? && (x & 3) == 3
    0
  end

  def local_or
    x = @len
    return 0 if x.nil? || (x = nil).is_a?(Integer)
    x & 7
  end

  def clear
    @len = nil
    0
  end
end

# Names the defs above, so their errors stay errors.
[:and_expr, :if_and, :local, :local_or, :or_return, :ternary_and, :while_and, :written].size
