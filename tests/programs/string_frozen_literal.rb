# frozen_string_literal: true

a = "lit"
puts a.frozen?
puts (+a).frozen?
b = +"ab"
b << "c"
puts b
puts "#{a}".frozen?
begin
  a << "x"
rescue FrozenError => e
  puts e.message
end
a << "y"
