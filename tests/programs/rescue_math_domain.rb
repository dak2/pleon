begin
  puts Math.sqrt(-1.0)
rescue Math::DomainError => e
  puts "dom #{e.message}"
end

begin
  Math.sqrt(-4)
rescue => d
  puts d.message
end

def rx_root(x)
  Math.sqrt(x)
rescue Math::DomainError
  -1.0
end

puts rx_root(9.0)
puts rx_root(-9.0)
puts Math.sqrt(-1.0)
