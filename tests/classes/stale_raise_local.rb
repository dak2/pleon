def raising_nothing #: () -> nil
  nil
end

def raising_and_right(x) #: (Integer?) -> void
  if x && (x = nil).nil?
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def raising_or_right(x) #: (Integer?) -> void
  if x.nil? || (x = nil).nil? && false
  else
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def raising_guard(x) #: (Integer?) -> void
  return unless x && (x = nil).nil?
  p x + 3
rescue NoMethodError => e
  puts e.message
end

def raising_ternary(x) #: (Integer?) -> void
  p((x && (x = nil).nil?) ? x + 3 : 0)
rescue NoMethodError => e
  puts e.message
end

def raising_argument(x) #: (Integer?) -> void
  if x && p((x = nil)).nil?
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def raising_in_block(x) #: (Integer?) -> void
  if x && [1].all? { (x = nil).nil? }
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def raising_loop_condition(x) #: (Integer?) -> void
  while x && (x = nil).nil?
    p x + 3
    break
  end
rescue NoMethodError => e
  puts e.message
end

def raising_loop_exit(x) #: (Integer?) -> void
  until x && (x = nil).nil?
  end
  p x + 3
rescue NoMethodError => e
  puts e.message
end

def raising_type_test(x) #: (Integer?) -> void
  if x.is_a?(Integer) && (x = nil).nil?
    p x + 1
  end
rescue NoMethodError => e
  puts e.message
end

def raising_when_values(x) #: (Integer?) -> void
  case
  when true, (x = 5) > 0
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def raising_when_subject(x) #: (Integer?) -> void
  case x
  when ((x = nil) || 100)
    p :a
  when Integer
    p x + 3
  end
rescue NoMethodError => e
  puts e.message
end

def raising_pattern_guard(x) #: (Integer?) -> void
  case x
  in Integer if (x = raising_nothing)
    p :a
  in Integer
    p x + 3
  else
    p :b
  end
rescue NoMethodError => e
  puts e.message
end

def raising_pattern_guard_state(x) #: (Integer?) -> void
  x = 5
  case 1
  in Integer if (x = raising_nothing)
    p :a
  else
    p :b
  end
  p x + 3
rescue NoMethodError => e
  puts e.message
end

def raising_element_or_write(x) #: (Integer?) -> void
  a = [] #: Array[Integer?]
  a << 1
  a[0] ||= (x = 5)
  p x + 3
rescue NoMethodError => e
  puts e.message
end

raising_and_right(1)
raising_and_right(nil)
raising_or_right(1)
raising_or_right(nil)
raising_guard(1)
raising_guard(nil)
raising_ternary(1)
raising_ternary(nil)
raising_argument(1)
raising_argument(nil)
raising_in_block(1)
raising_in_block(nil)
raising_loop_condition(1)
raising_loop_condition(nil)
raising_loop_exit(1)
raising_type_test(1)
raising_type_test(nil)
raising_when_values(1)
raising_when_values(nil)
raising_when_subject(1)
raising_when_subject(nil)
raising_pattern_guard(1)
raising_pattern_guard(nil)
raising_pattern_guard_state(1)
raising_pattern_guard_state(nil)
raising_element_or_write(1)
raising_element_or_write(nil)
