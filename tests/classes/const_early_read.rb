class EarlyHash
  def self.probe
    MODE[:a] || 0
  rescue NameError => e
    puts e.message
    -1
  end

  FIRST = probe
  MODE = { a: 1 }.freeze
end

class EarlyScalar
  def self.probe
    LIMIT
  rescue NameError => e
    puts e.message
    -1
  end

  FIRST = probe
  LIMIT = 3
end

class EarlyNested
  def self.probe
    MODE[:a] || 0
  rescue NameError => e
    puts e.message
    -1
  end

  class Inner
    FIRST = EarlyNested.probe
  end

  MODE = { a: 1 }.freeze
end

class LateHash
  MODE = { a: 1 }.freeze
  LIMIT = 4

  class Inner
    SEEN = MODE[:a] + LIMIT
  end
end

p EarlyHash::FIRST, EarlyHash::MODE[:a]
p EarlyScalar::FIRST, EarlyScalar::LIMIT
p EarlyNested::Inner::FIRST, EarlyNested::MODE[:a]
p LateHash::Inner::SEEN

class EarlyNew
  class Probe
    attr_reader :seen

    def initialize
      @seen = reading
    end

    def reading
      LIMIT
    rescue NameError => e
      puts e.class
      -1
    end
  end

  MADE = Probe.new
  LIMIT = 5
end

p EarlyNew::MADE.seen, EarlyNew::LIMIT
