def bhf_aset(h)
  h[1] = 3
end

def bhf_op_write(h)
  h[1] += 3
end

def bhf_or_write(h)
  h[3] ||= 3
end

def bhf_or_write_optional(h)
  h[2] ||= "b"
end

def bhf_table
  { 1 => "a", 2 => nil }
end

def bhf_multiple(h)
  h[1], x = 3, 4
  puts x
end

def bhf_explicit(h)
  h.[]=(1, 3)
end

def bhf_remove(h)
  h.delete(1)
end

h = { 1 => 2 }.freeze
begin
  bhf_aset(h)
rescue FrozenError => e
  puts e.message
  puts e.backtrace
end
begin
  bhf_op_write(h)
rescue FrozenError => e
  puts e.backtrace
end
begin
  bhf_or_write(h)
rescue FrozenError => e
  puts e.backtrace
end
begin
  bhf_or_write_optional(bhf_table.freeze)
rescue FrozenError => e
  puts e.backtrace
end
begin
  bhf_multiple(h)
rescue FrozenError => e
  puts e.backtrace
end
begin
  bhf_explicit(h)
rescue FrozenError => e
  puts e.backtrace
end
begin
  bhf_remove(h)
rescue FrozenError => e
  puts e.backtrace
end
bhf_aset(h)
