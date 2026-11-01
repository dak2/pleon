class Duck
  include Swim
  include Walk
end

module Walk
  def walk
    @steps
  end
end

class Goose
  include Walk
end

Walk.new
puts Goose.new.is_a?(Walk)
