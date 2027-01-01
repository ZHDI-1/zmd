```mermaid
flowchart TB
A --> B --> C
C -->|retry the operation after a transient failure| A
```
