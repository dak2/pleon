class DefGuard
  def present
    if defined?(DefGuard)
      1
    else
      "x"
    end
  end

  def absent
    return 5 unless defined?(DefGuardNope)
    "never"
  end

  def inverted
    unless defined?(DefGuardNope)
      "none"
    else
      DefGuardNope.size
    end
  end

  def inverted_present
    unless defined?(DefGuard)
      DefGuardNope.size
    else
      7
    end
  end

  def both
    if defined?(DefGuardNope) && DefGuardNope.size
      1
    elsif defined?(DefGuard) || DefGuardNope.size
      2
    else
      3
    end
  end

  def negated
    if !defined?(DefGuardNope)
      "no"
    else
      DefGuardNope.size
    end
  end
end

g = DefGuard.new
p g.present
p g.absent
p g.inverted
p g.inverted_present
p g.both
p g.negated
puts "guarded" if defined?(DefGuardNope) && DefGuardNope.size > 1
puts "or" if defined?(DefGuard) || DefGuardNope.size > 1
puts "unless" unless defined?(DefGuardNope)
n = defined?(DefGuard) ? 1 : nil
p n.to_s
w = defined?(DefGuardNope) ? DefGuardNope.size : 0
p w
i = 0
i += 1 while defined?(DefGuard) && i < 3
p i
puts(defined?(String) ? "core" : "none")
