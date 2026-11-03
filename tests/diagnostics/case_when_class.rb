module Walk
  def walk
    1
  end
end

class Goose
  include Walk
end

g = Goose.new
case g
when Walk then puts 1
end
y = [1].first
case y
when Integer
  puts y.length
end
