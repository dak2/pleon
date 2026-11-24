class ConstBranches
  def never(s)
    s.is_a?(Integer) ? s : -1
  end

  def always(s)
    s.is_a?(String) ? s.size : -1
  end

  def negated(s)
    unless s.is_a?(Integer)
      s.size
    end
  end

  def no_else(s)
    if s.is_a?(Integer) then s end
  end

  def chain(s)
    if s.is_a?(Integer)
      0
    elsif s.is_a?(String)
      1
    else
      2
    end
  end

  def traced(s)
    if note(s).is_a?(Integer) then 0 else 1 end
  end

  def both(s)
    if s.is_a?(Integer)
      y = 1
    else
      y = 2
    end
    y
  end

  def live_local(s)
    if s.is_a?(String)
      y = 3
    else
      raise "unreached"
    end
    y
  end

  def live_raises(s)
    x = s.is_a?(String) ? raise("live") : 1
    x + 1
  end

  def dead_return(s)
    guarded(s) { 0 } + 1
  end

  def dead_local_raise(s)
    if s.is_a?(String)
      raise "diverged"
    else
      y = 4
    end
    y
  end

  def note(s)
    p s
    s
  end

  def guarded(s)
    if s.is_a?(Integer)
      return yield
    end
    raise "no return"
  end
end

c = ConstBranches.new
p c.never("a"), c.always("ab"), c.negated("abc"), c.no_else("a"), c.chain("a")
p c.traced("t"), c.both("a"), c.live_local("a")
begin
  c.live_raises("a")
rescue => e
  puts e.message
end
begin
  c.dead_return("a")
rescue => e
  puts e.message
end
begin
  c.dead_local_raise("a")
rescue => e
  puts e.message
end
