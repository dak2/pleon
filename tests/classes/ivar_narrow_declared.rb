class DeclValue
  def initialize(x)
    @x = x
  end

  def retest
    if @x
      y = @x
      if y
        return 1
      end
    end
    0
  end

  def nil_compare
    if @x
      y = @x
      return y == nil
    end
    true
  end

  def fallback
    if @x
      y = @x
      return y || 1
    end
    -1
  end

  def written_condition
    if @x
      if (y = @x)
        return y
      end
    end
    -1
  end

  def pushed
    if @x
      z = [@x]
      z << nil
      p z
    end
  end

  def stored
    if @x
      h = {k: @x}
      h[:k] = nil
      p h[:k]
    end
  end

  def swapped
    if @x
      a, b = @x, 1
      a = nil
      p a, b
    end
  end

  def member
    if @x
      return [@x, @x].include?(nil)
    end
    true
  end

  def matched
    if @x
      case @x
      in nil then return "nil"
      else return "some"
      end
    end
    "none"
  end
end

[DeclValue.new(3), DeclValue.new(nil)].each do |v|
  p v.retest
  p v.nil_compare
  p v.fallback
  p v.written_condition
  v.pushed
  v.stored
  v.swapped
  p v.member
  puts v.matched
end
