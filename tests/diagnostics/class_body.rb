class Pair < Late.new
end

class Bare
  attr_reader :n
  attr_writer "n"
  puts 1
end

puts Bare.name
